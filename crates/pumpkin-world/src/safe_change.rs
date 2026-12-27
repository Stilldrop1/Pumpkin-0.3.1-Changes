//! Changes a whole world without putting it at risk: the work happens on a copy, which only takes
//! the place of the world when everything went well.
use std::ffi::OsString;
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The copy that is being worked on.
const COPY: &str = ".changing";
/// The world as it was, while the copy takes its place.
const OLD: &str = ".switching";

fn beside(world: &Path, ending: &str) -> Result<PathBuf> {
    let name = world.file_name();
    let mut name: OsString = name.ok_or(ErrorKind::InvalidInput)?.to_owned();
    name.push(ending);
    Ok(world.with_file_name(name))
}

/// Cleans up after a change that was interrupted. Call it before anything opens the world.
pub fn recover(world: &Path) -> Result<()> {
    let (copy, old) = (beside(world, COPY)?, beside(world, OLD)?);
    if old.try_exists()? {
        if world.try_exists()? {
            keep(world, &old)?;
        } else {
            fs::rename(&old, world)?;
        }
    }
    if copy.try_exists()? {
        fs::remove_dir_all(copy)?;
    }
    Ok(())
}

/// Runs `change` on a copy of the world, which then takes its place. The old one stays beside it.
/// If anything fails, the world is as it was.
///
/// Returns where the old world is now, or nothing if there is no world yet.
pub fn change<T, E: From<Error>>(
    world: &Path,
    change: impl FnOnce(&Path) -> std::result::Result<T, E>,
) -> std::result::Result<(T, Option<PathBuf>), E> {
    recover(world)?;
    if !world.try_exists()? {
        return Ok((change(world)?, None));
    }
    let (copy, old) = (beside(world, COPY)?, beside(world, OLD)?);
    let changed = copy_folder(world, &copy)
        .map_err(E::from)
        .and_then(|()| change(&copy));
    let result = match changed {
        Ok(result) => result,
        Err(error) => {
            fs::remove_dir_all(&copy)?;
            return Err(error);
        }
    };
    fs::rename(world, &old)?;
    if let Err(error) = fs::rename(&copy, world) {
        fs::rename(&old, world)?;
        return Err(error.into());
    }
    Ok((result, Some(keep(world, &old)?)))
}

/// Gives the old world a name that is still free.
fn keep(world: &Path, old: &Path) -> Result<PathBuf> {
    let mut number = 1;
    loop {
        let kept = beside(world, &format!(".old-{number}"))?;
        if !kept.try_exists()? {
            fs::rename(old, &kept)?;
            return Ok(kept);
        }
        number += 1;
    }
}

fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        // Follows links, so that the copy has files of its own.
        if fs::metadata(entry.path())?.is_dir() {
            copy_folder(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), &to)?;
            fs::File::options().write(true).open(&to)?.sync_all()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(world: &Path, text: &str) -> Result<()> {
        fs::create_dir_all(world.join("region"))?;
        fs::write(world.join("region/r.0.0.mca"), text)
    }

    fn read(world: &Path) -> Result<String> {
        fs::read_to_string(world.join("region/r.0.0.mca"))
    }

    #[test]
    fn a_world_is_changed_completely_or_not_at_all() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let world = folder.path().join("world");
        write(&world, "old")?;

        let failed = change(&world, |copy| {
            write(copy, "half")?;
            Err::<(), _>(Error::other("broken chunk"))
        });
        assert!(failed.is_err());
        assert_eq!(read(&world)?, "old");
        assert_eq!(fs::read_dir(folder.path())?.count(), 1);

        let ((), kept) = change(&world, |copy| write(copy, "new"))?;
        assert_eq!(read(&world)?, "new");
        assert_eq!(read(&kept.ok_or(ErrorKind::NotFound)?)?, "old");
        Ok(())
    }

    #[test]
    fn an_interrupted_change_is_cleaned_up() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let world = folder.path().join("world");
        let (copy, old) = (beside(&world, COPY)?, beside(&world, OLD)?);

        // Stopped while it was working.
        write(&world, "old")?;
        write(&copy, "half")?;
        recover(&world)?;
        assert_eq!(read(&world)?, "old");
        assert!(!copy.exists());

        // Stopped before the copy took its place.
        fs::rename(&world, &old)?;
        write(&copy, "new")?;
        recover(&world)?;
        assert_eq!(read(&world)?, "old");

        // Stopped right after that.
        write(&old, "older")?;
        recover(&world)?;
        assert_eq!(read(&world)?, "old");
        assert_eq!(read(&beside(&world, ".old-1")?)?, "older");
        Ok(())
    }
}
