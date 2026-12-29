//! `pumpkin-mod-tools`, for authors of mods.
use pumpkin_mod_loader::declarations;
use pumpkin_mod_loader::package::Role;
use pumpkin_mod_tools::{ToolError, package, signing};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
pumpkin-mod-tools pack <folder> <new package.zip>
    Makes a package from a folder with a mod.toml.
pumpkin-mod-tools check <package.zip>
    Checks a package and asks its code what it adds, as a server does.
pumpkin-mod-tools new-key <new file>
    Makes a secret key and shows the public key. Keep the file to yourself.
pumpkin-mod-tools sign <package.zip> <key file>
    Puts package.zip.sig next to the package.
pumpkin-mod-tools verify <package.zip> <public key>
    Checks package.zip.sig.";

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let (text, code) = match run(&arguments) {
        Ok(text) => (text, ExitCode::SUCCESS),
        Err(error) => (error.to_string(), ExitCode::FAILURE),
    };
    let _ = writeln!(std::io::stdout(), "{text}");
    code
}

fn run(arguments: &[&str]) -> Result<String, ToolError> {
    Ok(match arguments {
        ["pack", folder, new] => {
            let bytes = package::pack(Path::new(folder))?;
            write_new(Path::new(new), &bytes)?;
            format!("Wrote {new}")
        }
        ["check", path] => {
            let package = package::open(&read(Path::new(path))?)?;
            let manifest = package.manifest();
            let code = package.module(Role::Server);
            let code = code.ok_or(ToolError::NoServerCode)?;
            let added = declarations::try_out(&manifest.id, code)
                .map_err(|error| ToolError::Declare(Box::new(error)))?;
            let (id, version, count) = (&manifest.id, &manifest.version, added.len());
            format!("{id} {version} is fine and declares {count} thing(s)")
        }
        ["new-key", new] => {
            let (secret, public) = signing::new_key();
            write_new(Path::new(new), &secret)?;
            format!("The public key is {public}")
        }
        ["sign", path, key] => {
            let package = package::open(&read(Path::new(path))?)?;
            let secret = read_exact(Path::new(key))?;
            let signature = signing::sign(&package, &secret);
            write_new(&signature_of(path), &signature)?;
            format!("Signed with the key {}", signing::public_key(&secret))
        }
        ["verify", path, key] => {
            let package = package::open(&read(Path::new(path))?)?;
            signing::check(&package, &read_exact(&signature_of(path))?, key)?;
            "The signature is right".to_owned()
        }
        _ => USAGE.to_owned(),
    })
}

/// Servers look for it there.
fn signature_of(package: &str) -> PathBuf {
    Path::new(package).with_extension("zip.sig")
}

fn read(path: &Path) -> Result<Vec<u8>, ToolError> {
    fs::read(path).map_err(|error| ToolError::File(path.to_owned(), error))
}

fn read_exact<const N: usize>(path: &Path) -> Result<[u8; N], ToolError> {
    let bytes = read(path)?;
    bytes
        .try_into()
        .map_err(|_| ToolError::Size(path.to_owned()))
}

/// Never replaces a file, which could be a key.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| ToolError::File(path.to_owned(), error))
}

#[cfg(test)]
mod tests {
    use super::{read, run, write_new};
    use pumpkin_mod_tools::package::open;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_signature_belongs_to_one_package_and_key() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
        let manifest = "format = 2\nid = \"lamps\"\nversion = \"1.0.0\"\nhost_api = \"^1\"\n\
            client_requirement = \"server-only\"\n[modules.server]\npath = \"server.wasm\"\n\
            world = \"pumpkin:mod/server@1.0.0\"\n";
        write_new(path("mod.toml").as_ref(), manifest.as_bytes()).unwrap();
        write_new(path("server.wasm").as_ref(), b"code").unwrap();
        let (package, key) = (path("lamps.zip"), path("secret"));
        run(&["pack", &path("."), &package]).unwrap();
        assert!(open(&read(package.as_ref()).unwrap()).is_ok());

        let public = run(&["new-key", &key]).unwrap();
        let public = public.rsplit(' ').next().unwrap();
        assert!(run(&["new-key", &key]).is_err());
        run(&["sign", &package, &key]).unwrap();
        assert!(run(&["verify", &package, public]).is_ok());
        assert!(run(&["verify", &package, &"0".repeat(64)]).is_err());
        // The code is not WebAssembly.
        assert!(run(&["check", &package]).is_err());
    }
}
