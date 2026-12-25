use std::io::IsTerminal;

use anyhow::{Context, Result, bail};

use crate::common::{TildePath, paths};
use crate::game::config::{InstantGameConfig, games_config_path};
use crate::game::setup_choice::{Choice, select};
use crate::menu_utils::{DialogOutcome, FzfWrapper, HeaderBuilder};
use crate::restic::error::ResticError;
use crate::ui::catppuccin::colors;
use crate::ui::nerd_font::NerdFont;

use super::init::{RepositoryIntent, prepare_repository};
use super::rclone;

pub struct GameRepositoryManager;

#[derive(Default)]
pub struct InitOptions {
    pub repo: Option<String>,
    pub password: Option<String>,
    pub existing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitOutcome {
    Ready,
    Cancelled,
}

impl GameRepositoryManager {
    pub fn initialize_game_manager(_debug: bool, options: InitOptions) -> Result<InitOutcome> {
        let mut config = InstantGameConfig::load().context("Failed to load game configuration")?;
        if let Some(repo) = options.repo {
            let repository = normalize_repository(&repo)?;
            let password = options.password.unwrap_or_else(default_password);
            validate_password(&password)?;
            let intent = if options.existing {
                RepositoryIntent::Connect
            } else {
                RepositoryIntent::Create
            };
            println!("Checking backup storage: {repository}");
            prepare_repository(&repository, &password, intent)?;
            save_repository(&mut config, &repository, password)?;
            print_completion(&repository)?;
            return Ok(InitOutcome::Ready);
        }

        if !std::io::stdin().is_terminal() {
            bail!(
                "Interactive setup needs a terminal. Use `ins game init --repo PATH` to create backups, or add --existing to connect. Use --password only for a custom repository password."
            );
        }
        run_wizard(&mut config, options)
    }
}

fn default_password() -> String {
    InstantGameConfig::default().repo_password
}

fn choose<T: Clone>(header: HeaderBuilder, choices: Vec<Choice<T>>) -> Result<Option<T>> {
    Ok(select(header, choices)?.map(|choice| choice.value))
}

fn choose_intent() -> Result<Option<RepositoryIntent>> {
    choose(
        HeaderBuilder::new(NerdFont::BackupRestore, "Set up game backups")
            .subtitle("Verify storage before saving."),
        vec![
            Choice {
                icon: NerdFont::Plus,
                color: colors::GREEN,
                label: "Create new backups",
                description: "Start a new backup repository in a dedicated folder.",
                tip: "Choose this on your first device. Existing repositories will never be overwritten.",
                value: RepositoryIntent::Create,
            },
            Choice {
                icon: NerdFont::Link,
                color: colors::BLUE,
                label: "Connect existing backups",
                description: "Use the same storage account and backup folder as your other device.",
                tip: "After connecting, choose which games to set up here.",
                value: RepositoryIntent::Connect,
            },
        ],
    )
}

#[derive(Clone, Copy)]
enum Storage {
    Cloud,
    Local,
    Advanced,
}

fn choose_storage() -> Result<Option<String>> {
    loop {
        let Some(storage) = choose(
            HeaderBuilder::new(NerdFont::Database, "Where should game backups live?")
                .subtitle("Select a storage location."),
            vec![
                Choice {
                    icon: NerdFont::CloudSync,
                    color: colors::SAPPHIRE,
                    label: "Cloud storage (rclone)",
                    description: "Choose a cloud account with rclone, then select a folder for game backups.",
                    tip: "Use the same account and folder on every device.",
                    value: Storage::Cloud,
                },
                Choice {
                    icon: NerdFont::Folder,
                    color: colors::PEACH,
                    label: "Local folder",
                    description: "Store backups on this computer, an external drive or a mounted network share.",
                    tip: "Choose a folder separate from your game saves. A local folder alone does not sync across devices.",
                    value: Storage::Local,
                },
                Choice {
                    icon: NerdFont::Terminal,
                    color: colors::MAUVE,
                    label: "Advanced: repository URL",
                    description: "Enter a restic backend URL. Configure the backend tools and credentials first.",
                    tip: "Examples\nsftp:user@host:/backups/games\nrclone:remote:folder",
                    value: Storage::Advanced,
                },
            ],
        )?
        else {
            return Ok(None);
        };
        let selected = match storage {
            Storage::Cloud => rclone::choose_repository()?,
            Storage::Local => prompt_local_repository()?,
            Storage::Advanced => prompt_advanced_repository()?,
        };
        if selected.is_some() {
            return Ok(selected);
        }
        // Cancelling a storage-specific screen returns to storage selection.
    }
}

fn prompt_local_repository() -> Result<Option<String>> {
    let default = paths::default_games_repo_path()
        .to_string_lossy()
        .to_string();
    loop {
        let header = HeaderBuilder::new(NerdFont::Folder, "Choose a local backup folder")
            .field("Default", &default)
            .subtitle("Enter an absolute path or ~/folder, or leave blank for the default.")
            .subtitle("Keep backups separate from your game's save folder.");
        match FzfWrapper::builder()
            .header(header)
            .prompt("Folder")
            .input()
            .input_dialog()?
        {
            DialogOutcome::Cancelled => return Ok(None),
            DialogOutcome::Submitted(input) => {
                let input = if input.trim().is_empty() {
                    &default
                } else {
                    input.trim()
                };
                let path = TildePath::from_str(input);
                if !path.as_path().is_absolute() {
                    FzfWrapper::message("Use an absolute folder path or a path starting with ~/.")?;
                    continue;
                }
                return Ok(Some(path.as_path().to_string_lossy().to_string()));
            }
        }
    }
}

fn prompt_advanced_repository() -> Result<Option<String>> {
    loop {
        let header = HeaderBuilder::new(
            NerdFont::Terminal,
            "Enter a restic repository URL or absolute path",
        )
        .field("SFTP", "sftp:user@host:/backups/games")
        .field("rclone", "rclone:remote:folder");
        match FzfWrapper::builder()
            .header(header)
            .prompt("Repository")
            .input()
            .input_dialog()?
        {
            DialogOutcome::Cancelled => return Ok(None),
            DialogOutcome::Submitted(input) => match normalize_repository(&input) {
                Ok(repository) => return Ok(Some(repository)),
                Err(error) => FzfWrapper::message(&error.to_string())?,
            },
        }
    }
}

fn normalize_repository(input: &str) -> Result<String> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(char::is_control) {
        bail!("Enter a repository URL or absolute folder path.");
    }
    let path = TildePath::from_str(input);
    if !path.as_path().is_absolute() && !input.contains(':') {
        bail!("Use an absolute folder path, ~/path, or a restic backend URL.");
    }
    Ok(path.as_path().to_string_lossy().to_string())
}

#[derive(Clone, Copy)]
enum ReviewAction {
    Proceed,
    Storage,
    Password,
    Intent,
}

fn review(
    repository: &str,
    password: &str,
    intent: RepositoryIntent,
    error: Option<&str>,
) -> Result<Option<ReviewAction>> {
    let action = match intent {
        RepositoryIntent::Create => "Create new backups",
        RepositoryIntent::Connect => "Connect existing backups",
    };
    let password_info = if password == default_password() {
        "Built-in. No private encryption."
    } else {
        "Custom. Stored locally in plaintext."
    };
    let mut header = HeaderBuilder::new(NerdFont::BackupRestore, "Review backup setup")
        .field("Action", action)
        .field("Storage", repository)
        .field("Password", password_info)
        .subtitle("No saves will be restored or paths changed.");
    if let Some(error) = error {
        header = header
            .field("Storage check failed", error)
            .subtitle("No settings were saved. Edit a setting or retry.");
    }
    choose(
        header,
        vec![
            Choice {
                icon: NerdFont::Check,
                color: colors::GREEN,
                label: "Continue: verify and save",
                description: "Verify access before saving the settings on this device.",
                tip: "Creating writes a new repository. Connecting checks the existing one without restoring saves.",
                value: ReviewAction::Proceed,
            },
            Choice {
                icon: NerdFont::FolderOpen,
                color: colors::BLUE,
                label: "Change storage location",
                description: "Choose another remote, folder or repository URL.",
                tip: "To connect, match the backup location on your other device.",
                value: ReviewAction::Storage,
            },
            Choice {
                icon: NerdFont::Key,
                color: colors::PEACH,
                label: "Repository password",
                description: "Choose the built-in password or enter a custom one.",
                tip: "This setting cannot change the password of an existing repository.",
                value: ReviewAction::Password,
            },
            Choice {
                icon: NerdFont::Refresh,
                color: colors::MAUVE,
                label: "Change backup action",
                description: "Switch between creating a repository and connecting to an existing one.",
                tip: "Choose Connect if another device already uses this folder.",
                value: ReviewAction::Intent,
            },
        ],
    )
}

fn prompt_password(intent: RepositoryIntent) -> Result<Option<String>> {
    let Some(custom) = choose(
        HeaderBuilder::new(NerdFont::Key, "Repository password")
            .subtitle("Reconnect with the same password."),
        vec![
            Choice {
                icon: NerdFont::Key,
                color: colors::BLUE,
                label: "Use built-in password",
                description: "Every instantCLI installation knows this password. You can connect another device without copying a password.",
                tip: "There is no private encryption. Restrict access to your storage account or backup folder.",
                value: false,
            },
            Choice {
                icon: NerdFont::Lock,
                color: colors::PEACH,
                label: "Use a custom password",
                description: "Use the same password on all devices. Automatic sync stores it in plaintext in the local games.toml file.",
                tip: "Keep a separate copy. A lost password cannot be reset to recover backups.",
                value: true,
            },
        ],
    )?
    else {
        return Ok(None);
    };
    if !custom {
        return Ok(Some(default_password()));
    }
    loop {
        let builder = FzfWrapper::builder()
            .prompt(match intent {
                RepositoryIntent::Create => "New repository password",
                RepositoryIntent::Connect => "Password for existing backups",
            })
            .password();
        let outcome = match intent {
            RepositoryIntent::Create => builder.with_confirmation().password_dialog()?,
            RepositoryIntent::Connect => builder.password_dialog()?,
        };
        match outcome {
            DialogOutcome::Cancelled => return Ok(None),
            DialogOutcome::Submitted(password) => match validate_password(&password) {
                Ok(()) => return Ok(Some(password)),
                Err(error) => FzfWrapper::message(&error.to_string())?,
            },
        }
    }
}

fn validate_password(password: &str) -> Result<()> {
    if password.is_empty() || password.contains(['\0', '\n', '\r']) {
        bail!("The repository password cannot be empty or contain NUL/newline characters.");
    }
    Ok(())
}

fn run_wizard(config: &mut InstantGameConfig, options: InitOptions) -> Result<InitOutcome> {
    let (mut intent, mut repository, mut password) = if config.is_initialized() {
        (
            RepositoryIntent::Connect,
            config.repo.as_path().to_string_lossy().to_string(),
            config.repo_password.clone(),
        )
    } else {
        let intent = if options.existing {
            RepositoryIntent::Connect
        } else {
            let Some(intent) = choose_intent()? else {
                return Ok(InitOutcome::Cancelled);
            };
            intent
        };
        let Some(repository) = choose_storage()? else {
            return Ok(InitOutcome::Cancelled);
        };
        (intent, repository, default_password())
    };
    if let Some(supplied) = options.password {
        validate_password(&supplied)?;
        password = supplied;
    }
    let mut error = None;
    loop {
        match review(&repository, &password, intent, error.as_deref())? {
            None => {
                println!("Backup setup cancelled. Repository settings unchanged.");
                return Ok(InitOutcome::Cancelled);
            }
            Some(ReviewAction::Storage) => {
                if let Some(selected) = choose_storage()? {
                    repository = selected;
                    error = None;
                }
            }
            Some(ReviewAction::Password) => {
                if let Some(selected) = prompt_password(intent)? {
                    password = selected;
                    error = None;
                }
            }
            Some(ReviewAction::Intent) => {
                if let Some(selected) = choose_intent()? {
                    intent = selected;
                    error = None;
                }
            }
            Some(ReviewAction::Proceed) => {
                println!("Checking backup storage: {repository}");
                match prepare_repository(&repository, &password, intent) {
                    Ok(()) => {
                        save_repository(config, &repository, password)?;
                        print_completion(&repository)?;
                        return Ok(InitOutcome::Ready);
                    }
                    Err(failure) => error = Some(connection_guidance(&failure)),
                }
            }
        }
    }
}

fn connection_guidance(error: &anyhow::Error) -> String {
    match error.downcast_ref::<ResticError>() {
        Some(ResticError::InvalidPassword) => "The repository password is incorrect. Choose Repository password and enter the password used when these backups were created.".to_string(),
        Some(ResticError::RepositoryLocked) => "The repository is locked. Wait for other backup operations to finish, then retry.".to_string(),
        _ => format!("{error:#}\nCheck your network, storage credentials and folder. For rclone, use the storage picker to test or reconfigure the remote."),
    }
}

fn save_repository(
    config: &mut InstantGameConfig,
    repository: &str,
    password: String,
) -> Result<()> {
    let mut owner_locks = Vec::new();
    if config.repo.as_path().to_string_lossy() != repository {
        let mut installations = crate::game::config::InstallationsConfig::load()?;
        if installations
            .installations
            .iter()
            .filter_map(|installation| installation.saves.as_ref())
            .chain(
                installations
                    .save_groups
                    .iter()
                    .map(|binding| &binding.saves),
            )
            .any(|saves| saves.pending_restore.is_some())
        {
            bail!(
                "A game restore is incomplete. Finish `ins game setup` with the current repository before changing storage."
            );
        }
        for id in config.bound_owner_ids(&installations) {
            owner_locks.push(crate::game::save_runtime::SaveLock::owner(&id)?);
        }
        // Bind legacy installations to the old location BEFORE saving the new
        // one. If either write fails, sync must not silently use the new storage.
        for installation in installations
            .installations
            .iter_mut()
            .filter_map(|installation| installation.saves.as_mut())
            .chain(
                installations
                    .save_groups
                    .iter_mut()
                    .map(|binding| &mut binding.saves),
            )
        {
            if installation.sync_repository.is_none() {
                installation.sync_repository =
                    Some(config.repo.as_path().to_string_lossy().to_string());
            }
        }
        installations
            .save()
            .context("Could not preserve game repository associations")?;
    }
    let mut updated = config.clone();
    updated.repo = TildePath::from_str(repository);
    updated.repo_password = password;
    updated.save().context("Storage is ready, but saving local settings failed. Re-run setup with 'Connect existing backups' to retry; do not create another repository.")?;
    *config = updated;
    Ok(())
}

fn print_completion(repository: &str) -> Result<()> {
    println!("Game backup storage is ready: {repository}");
    println!(
        "Settings and repository password are saved locally in {} (owner-only access).",
        games_config_path()?.display()
    );
    println!(
        "On another device: run `ins game setup`, choose Connect existing backups, and select the same storage folder. Custom passwords must also match."
    );
    println!(
        "Next: `ins game add` to track a game, or `ins game setup` to configure games found in backups."
    );
    println!(
        "Use `ins game launch` for automatic sync before/after play, or `ins game sync` for manual sync. Setup alone does not enable background sync."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};

    #[test]
    fn cancelling_local_input_does_not_select_default() {
        let _guard = MockQueue::new().input_cancelled().guard();
        assert!(prompt_local_repository().unwrap().is_none());
    }

    #[test]
    fn blank_local_input_deliberately_selects_default() {
        let _guard = MockQueue::new().input_string("").guard();
        assert_eq!(
            prompt_local_repository().unwrap(),
            Some(
                paths::default_games_repo_path()
                    .to_string_lossy()
                    .to_string()
            )
        );
    }

    #[test]
    fn default_password_requires_no_secret_input() {
        let _guard = MockQueue::new().select_index(0).guard();
        assert_eq!(
            prompt_password(RepositoryIntent::Create).unwrap(),
            Some(default_password())
        );
        assert_eq!(scripted_responses_remaining(), 0);
    }

    #[test]
    fn custom_password_preserves_spaces_and_cancels_cleanly() {
        {
            let _guard = MockQueue::new()
                .select_index(1)
                .password(" secret ")
                .guard();
            assert_eq!(
                prompt_password(RepositoryIntent::Connect).unwrap(),
                Some(" secret ".to_string())
            );
        }
        let _guard = MockQueue::new()
            .select_index(1)
            .password_cancelled()
            .guard();
        assert!(prompt_password(RepositoryIntent::Create).unwrap().is_none());
    }

    #[test]
    fn cancelling_review_keeps_configuration() {
        let mut config = InstantGameConfig::default();
        config.repo = TildePath::from_str("/old/repository");
        config.repo_password = "original".to_string();
        let _guard = MockQueue::new().cancel_selection().guard();
        assert_eq!(
            run_wizard(&mut config, InitOptions::default()).unwrap(),
            InitOutcome::Cancelled
        );
        assert_eq!(config.repo.display_string(), "/old/repository");
        assert_eq!(config.repo_password, "original");
    }

    #[test]
    fn cancelling_fresh_setup_before_storage_has_no_effect() {
        let mut config = InstantGameConfig::default();
        let _guard = MockQueue::new().select_index(0).cancel_selection().guard();
        assert_eq!(
            run_wizard(&mut config, InitOptions::default()).unwrap(),
            InitOutcome::Cancelled
        );
        assert!(!config.is_initialized());
    }

    #[test]
    fn rejects_empty_repository_and_relative_paths() {
        for input in ["", " ", "folder", "./folder", "remote:\nfolder"] {
            assert!(normalize_repository(input).is_err(), "{input:?}");
        }
        assert_eq!(
            normalize_repository("rclone:drive:game saves").unwrap(),
            "rclone:drive:game saves"
        );
    }

    #[test]
    fn password_errors_have_specific_recovery() {
        let error = anyhow::Error::new(ResticError::InvalidPassword);
        let message = connection_guidance(&error);
        assert!(message.contains("Repository password"));
        assert!(!message.contains("no restic repository"));
    }
}
