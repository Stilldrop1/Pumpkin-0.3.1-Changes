//! Files of data packs that are only loaded with some mod or setting.
//!
//! They have the key `pumpkin:load_if`, like those of mods.
use std::io::{Error, ErrorKind, Result};
use std::sync::OnceLock;

const KEY: &str = "\"pumpkin:load_if\"";

/// Returns the file without its conditions, or nothing if one does not hold.
pub type Check = Box<dyn Fn(&str) -> std::result::Result<Option<String>, String> + Send + Sync>;

static CHECK: OnceLock<Check> = OnceLock::new();

/// Sets what decides about the conditions. It is asked from the first data pack on, and only the
/// first call counts.
pub fn set_check(check: Check) {
    let _ = CHECK.set(check);
}

pub(super) fn apply(file: String) -> Result<String> {
    match CHECK.get() {
        Some(check) if file.contains(KEY) => ask(check, &file),
        _ => Ok(file),
    }
}

/// A file whose conditions do not hold is not there.
fn ask(check: &Check, file: &str) -> Result<String> {
    match check(file) {
        Ok(Some(file)) => Ok(file),
        Ok(None) => Err(Error::new(
            ErrorKind::NotFound,
            "its conditions do not hold",
        )),
        Err(error) => {
            let problem = format!("its conditions are wrong: {error}");
            tracing::error!("A file of a data pack is not used, as {problem}");
            Err(Error::new(ErrorKind::InvalidData, problem))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Check, ask};
    use std::io::ErrorKind;

    #[test]
    fn a_file_without_its_mod_is_not_there() {
        let check: Check = Box::new(|file| match file {
            "good" => Ok(Some("rest".to_owned())),
            "other" => Ok(None),
            _ => Err("no".to_owned()),
        });
        let kind = |file| ask(&check, file).map_err(|error| error.kind());
        assert_eq!(kind("good"), Ok("rest".to_owned()));
        assert_eq!(kind("other"), Err(ErrorKind::NotFound));
        assert_eq!(kind("bad"), Err(ErrorKind::InvalidData));
    }
}
