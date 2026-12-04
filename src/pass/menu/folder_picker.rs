use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::menu_utils::{DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;

use super::super::prompts::prompt_text_value;

#[derive(Clone)]
enum FolderChoice {
    UseThis,
    Folder(String),
    NewFolder,
    Parent,
    Cancel,
}

impl FzfSelectable for FolderChoice {
    fn fzf_display_text(&self) -> String {
        match self {
            Self::UseThis => format!(
                "{} Use This Folder",
                format_icon_colored(NerdFont::Check, colors::GREEN)
            ),
            Self::Folder(name) => format!(
                "{}{name}/",
                format_icon_colored(NerdFont::Folder, colors::BLUE)
            ),
            Self::NewFolder => format!(
                "{} New Folder",
                format_icon_colored(NerdFont::Plus, colors::GREEN)
            ),
            Self::Parent => format!("{} Parent Folder", format_back_icon()),
            Self::Cancel => format!("{} Cancel", format_back_icon()),
        }
    }
}

/// Browse the password store and return the folder the user picked.
///
/// Starting at the store root makes the root selectable; starting in a
/// subfolder lets the user walk up with the parent row. `None` means the
/// picker was cancelled.
pub(super) fn select_folder(store: &Path, start: &Path) -> Result<Option<PathBuf>> {
    let mut folder = start.to_path_buf();

    loop {
        let directory = checked_folder(store, &folder)?;
        let mut items = vec![FolderChoice::UseThis];
        items.extend(
            child_folders(&directory)?
                .into_iter()
                .map(FolderChoice::Folder),
        );
        items.push(FolderChoice::NewFolder);
        if !folder.as_os_str().is_empty() {
            items.push(FolderChoice::Parent);
        }
        items.push(FolderChoice::Cancel);

        let location = format!("/{}", folder.display());
        let selection = FzfWrapper::builder()
            .header(
                HeaderBuilder::new(NerdFont::Folder, "Select Destination Folder")
                    .field("Folder", &location)
                    .build(),
            )
            .prompt("Select")
            .responsive_layout()
            .items(items)
            .select_one()?;

        match selection {
            DialogOutcome::Submitted(FolderChoice::UseThis) => return Ok(Some(folder)),
            DialogOutcome::Submitted(FolderChoice::Folder(name)) => folder.push(name),
            DialogOutcome::Submitted(FolderChoice::Parent) => {
                folder.pop();
            }
            DialogOutcome::Submitted(FolderChoice::NewFolder) => {
                if let Some(name) = prompt_text_value(
                    &format!("Folder name in {location}"),
                    None,
                    false,
                    None,
                    None,
                )? {
                    match create_folder(store, &folder, &name) {
                        Ok(()) => folder.push(name),
                        Err(err) => FzfWrapper::message(&format!("{err:#}"))?,
                    }
                }
            }
            DialogOutcome::Cancelled | DialogOutcome::Submitted(FolderChoice::Cancel) => {
                return Ok(None);
            }
        }
    }
}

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

pub(super) fn child_folders(directory: &Path) -> Result<Vec<String>> {
    let mut folders = Vec::new();
    for entry in directory
        .read_dir()
        .with_context(|| format!("Could not read {}", directory.display()))?
    {
        let entry = entry?;
        if let Ok(name) = entry.file_name().into_string()
            && valid_folder_name(&name)
            && entry.file_type()?.is_dir()
        {
            folders.push(name);
        }
    }
    folders.sort_unstable();
    Ok(folders)
}

pub(super) fn create_folder(store: &Path, folder: &Path, name: &str) -> Result<()> {
    if !valid_folder_name(name) {
        bail!("Enter a single folder name without a leading dot, slashes, or control characters");
    }
    let path = checked_folder(store, folder)?.join(name);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .with_context(|| format!("Could not create folder '{}'", path.display()))
}

fn valid_folder_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};

    #[test]
    fn root_is_selectable_directly() -> Result<()> {
        let store = tempfile::tempdir()?;
        let _mock = MockQueue::new().select_index(0).guard();

        assert_eq!(
            select_folder(store.path(), Path::new(""))?,
            Some(PathBuf::new())
        );
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    fn picks_a_child_folder_then_the_current_folder() -> Result<()> {
        let store = tempfile::tempdir()?;
        fs::create_dir(store.path().join("mail"))?;
        let _mock = MockQueue::new()
            .select_index(1) // mail/ in the root picker
            .select_index(0) // Use This Folder in mail/
            .guard();

        assert_eq!(
            select_folder(store.path(), Path::new(""))?,
            Some(PathBuf::from("mail"))
        );
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    fn cancellation_returns_no_folder() -> Result<()> {
        let store = tempfile::tempdir()?;
        let _mock = MockQueue::new().cancel_selection().guard();

        assert_eq!(select_folder(store.path(), Path::new(""))?, None);
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }
}
