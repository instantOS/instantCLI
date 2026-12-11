use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Validate that a folder is inside the store and is a real directory.
pub(super) fn checked_folder(store: &Path, relative: &Path) -> Result<PathBuf> {
    let mut directory = store.to_path_buf();
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            bail!("Select a folder inside the password store");
        };
        directory.push(name);
        let metadata = directory
            .symlink_metadata()
            .with_context(|| format!("Could not open folder /{}", relative.display()))?;
        if !metadata.is_dir() {
            bail!(
                "/{} must be a folder inside the password store",
                relative.display()
            );
        }
    }
    Ok(directory)
}

/// Resolve the destination key for moving or renaming an entry into `folder`
/// with `name` as its leaf.
///
/// `pass mv` treats an existing directory at the target path as a request to
/// move the entry *inside* that directory. Both the bare name and the
/// `.gpg` entry path are therefore checked so a folder can never redirect a
/// move or cause a silent overwrite.
pub(super) fn entry_destination(store: &Path, folder: &Path, name: &str) -> Result<String> {
    if name.is_empty() || name.contains('/') {
        bail!("Enter a single entry name");
    }

    let directory = checked_folder(store, folder)?;
    ensure_destination_free(&directory, name)?;
    folder
        .join(name)
        .to_str()
        .map(str::to_owned)
        .context("Invalid destination path")
}

fn ensure_destination_free(directory: &Path, name: &str) -> Result<()> {
    for path in [directory.join(name), directory.join(format!("{name}.gpg"))] {
        match path.symlink_metadata() {
            Ok(_) => bail!("The destination already contains '{}'", path.display()),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("Could not check '{}'", path.display()));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn accepts_a_free_destination() -> Result<()> {
        let store = tempfile::tempdir()?;
        fs::create_dir(store.path().join("work"))?;

        assert_eq!(
            entry_destination(store.path(), Path::new(""), "github")?,
            "github"
        );
        assert_eq!(
            entry_destination(store.path(), Path::new("work"), "github")?,
            "work/github"
        );
        Ok(())
    }

    #[test]
    fn rejects_entry_and_folder_collisions() -> Result<()> {
        let store = tempfile::tempdir()?;
        fs::write(store.path().join("github.gpg"), b"entry")?;

        let err = entry_destination(store.path(), Path::new(""), "github")
            .expect_err("existing entry should block the destination");
        assert!(err.to_string().contains("already contains"));

        fs::remove_file(store.path().join("github.gpg"))?;
        fs::create_dir(store.path().join("github"))?;
        let err = entry_destination(store.path(), Path::new(""), "github")
            .expect_err("existing folder should block the destination");
        assert!(err.to_string().contains("already contains"));
        Ok(())
    }

    #[test]
    fn rejects_folders_outside_the_store() -> Result<()> {
        let store = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        std::os::unix::fs::symlink(outside.path(), store.path().join("linked"))?;

        assert!(checked_folder(store.path(), Path::new("linked")).is_err());
        assert!(entry_destination(store.path(), Path::new("linked"), "github").is_err());
        Ok(())
    }

    #[test]
    fn rejects_empty_and_nested_leaf_names() -> Result<()> {
        let store = tempfile::tempdir()?;

        assert!(entry_destination(store.path(), Path::new(""), "").is_err());
        assert!(entry_destination(store.path(), Path::new(""), "mail/github").is_err());
        Ok(())
    }
}
