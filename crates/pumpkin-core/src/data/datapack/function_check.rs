use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pumpkin_command::errors::command_syntax_error::CommandSyntaxError;
use tracing::error;

use super::{DatapackManager, function_loader::parse_function_lines};
use crate::command::CommandSender;
use crate::server::Server;

/// How much of the command vanilla shows before the wrong part.
const CONTEXT_AMOUNT: usize = 10;

impl DatapackManager {
    /// Logs the file and line of every command in a function that can not be parsed.
    // TODO: vanilla also drops the function. That needs every vanilla command to exist first.
    pub(crate) fn log_wrong_commands(&self, server: &Arc<Server>) {
        for problem in self.wrong_commands(server) {
            error!("{problem}");
        }
    }

    fn wrong_commands(&self, server: &Arc<Server>) -> Vec<String> {
        let mut files = BTreeMap::new();
        for pack in self.get_loaded_packs() {
            collect_functions(&pack.root_path.join("data"), &mut files);
        }
        let dispatcher = server.command_dispatcher.load();
        let source = CommandSender::Console.into_source(server);
        let mut problems = Vec::new();
        for (id, path) in files {
            // The loader already logged the files this can not read or split.
            let Ok(content) = fs::read(&path) else {
                continue;
            };
            let Ok(commands) = parse_function_lines(&String::from_utf8_lossy(&content)) else {
                continue;
            };
            for (line, command) in commands {
                // Macro lines only become commands once their variables are filled in.
                if command.starts_with('$') {
                    continue;
                }
                if let Err(error) = dispatcher.check_input(&command, &source) {
                    problems.push(format!(
                        "Wrong command in function {id} ({}): Whilst parsing command on line {line}: {}",
                        path.display(),
                        describe(error)
                    ));
                }
            }
        }
        problems
    }
}

/// Finds the function files of a pack by id. A later pack replaces the file of an earlier one.
fn collect_functions(data_dir: &Path, files: &mut BTreeMap<String, PathBuf>) {
    for namespace in directory_entries(data_dir) {
        let Some(name) = namespace.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        for folder in ["function", "functions"] {
            let base = namespace.join(folder);
            let mut pending = vec![base.clone()];
            while let Some(directory) = pending.pop() {
                for path in directory_entries(&directory) {
                    if path.is_dir() {
                        pending.push(path);
                    } else if path
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("mcfunction"))
                        && let Ok(relative) = path.strip_prefix(&base)
                    {
                        let relative = relative.with_extension("");
                        let id = relative.to_string_lossy().replace('\\', "/");
                        files.insert(format!("{name}:{id}"), path);
                    }
                }
            }
        }
    }
}

fn directory_entries(directory: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

/// Vanilla `CommandSyntaxException.getMessage`.
fn describe(error: CommandSyntaxError) -> String {
    let message = error.message.get_text();
    let Some(context) = error.context else {
        return message;
    };
    let before = context
        .input
        .get(..context.cursor)
        .unwrap_or(&context.input);
    let shown = before
        .char_indices()
        .rev()
        .nth(CONTEXT_AMOUNT - 1)
        .map_or(0, |(start, _)| start);
    let dots = if shown > 0 { "..." } else { "" };
    format!(
        "{message} at position {}: {dots}{}<--[HERE]",
        before.chars().count(),
        &before[shown..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support::server;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_wrong_command_names_its_file_and_line() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let packs = tempfile::tempdir()?;
        let pack = packs.path().join("datapacks/lines");
        let functions = pack.join("data/test/function/sub");
        fs::create_dir_all(&functions)?;
        fs::write(
            pack.join("pack.mcmeta"),
            r#"{"pack": {"description": "", "pack_format": 100}}"#,
        )?;
        let file = functions.join("f.mcfunction");
        fs::write(
            &file,
            "# fine\nsay \\\n  hi\n$say $(x)\ntime set \\\n  never\nnonsense\n",
        )?;
        server.datapack_manager.load_all(
            packs.path(),
            &["file/lines".to_owned()],
            &server.recipe_manager,
        );

        let problems = server.datapack_manager.wrong_commands(&server);
        server.shutdown().await;
        assert_eq!(problems.len(), 2, "{problems:?}");
        for (problem, line) in problems.iter().zip([5, 7]) {
            assert!(problem.starts_with("Wrong command in function test:sub/f ("));
            assert!(problem.contains("f.mcfunction"), "{problem}");
            assert!(
                problem.contains(&format!("Whilst parsing command on line {line}: ")),
                "{problem}"
            );
            assert!(problem.ends_with("<--[HERE]"), "{problem}");
        }
        Ok(())
    }
}
