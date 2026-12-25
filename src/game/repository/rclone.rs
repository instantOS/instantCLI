//! Guided selection of an rclone account and a backup folder within it.

use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};

use crate::common::deps::RCLONE;
use crate::common::package::{InstallResult, ensure_all, expose_dependency_commands};
use crate::game::setup_choice::select;
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

const DEFAULT_FOLDER: &str = "instant-games";

/// Choose a restic URL without creating a folder or probing repository existence.
/// Escaping a selection/input dialog or declining installation cancels setup.
pub(super) fn choose_repository() -> Result<Option<String>> {
    match ensure_all(&[&RCLONE])?.result {
        InstallResult::AlreadyInstalled | InstallResult::Installed => {}
        InstallResult::Declined => return Ok(None),
        InstallResult::NotAvailable { name, hint } => bail!("{name} is required. {hint}"),
        InstallResult::Failed { reason } => bail!("Could not install rclone: {reason}"),
    }
    choose_with(&mut SystemRclone)
}

trait RcloneBackend {
    fn list_remotes(&mut self) -> Result<Vec<String>>;
    fn configure(&mut self) -> Result<()>;
    fn check_root(&mut self, remote: &str) -> Result<()>;
}

struct SystemRclone;

impl RcloneBackend for SystemRclone {
    fn list_remotes(&mut self) -> Result<Vec<String>> {
        let output = Command::new("rclone")
            .arg("listremotes")
            .stdin(Stdio::null())
            .output()
            .context("Could not run rclone listremotes")?;
        ensure!(
            output.status.success(),
            "rclone listremotes failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        parse_remotes(std::str::from_utf8(&output.stdout).context("Remote names are not UTF-8")?)
    }

    fn configure(&mut self) -> Result<()> {
        let status = Command::new("rclone")
            .arg("config")
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .context("Could not start rclone config")?;
        ensure!(status.success(), "rclone config exited with {status}");
        Ok(())
    }

    fn check_root(&mut self, remote: &str) -> Result<()> {
        let root = remote_root(remote)?;
        // The chosen folder may not exist yet. Check only the account's root,
        // never interpret this directory listing as a restic repository check.
        let output = Command::new("rclone")
            .args(["lsd", "--", &root])
            .stdin(Stdio::null())
            .output()
            .context("Could not run rclone lsd")?;
        ensure!(
            output.status.success(),
            "Could not list {root} ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(())
    }
}

/// Check local configuration only; network and repository errors belong to sync.
pub(super) fn check_configured(repository: &str) -> Result<()> {
    let Some(remote) = repository_remote(repository)? else {
        return Ok(());
    };
    expose_dependency_commands(&[&RCLONE])?;
    ensure!(which::which("rclone").is_ok(), "rclone is not installed");
    ensure!(
        SystemRclone
            .list_remotes()?
            .iter()
            .any(|name| name == remote),
        "The rclone remote '{remote}' is not configured on this device. Run `rclone config` and create '{remote}' using the same storage account as your other devices. Keep the existing backup folder."
    );
    Ok(())
}

pub(super) fn repository_remote(repository: &str) -> Result<Option<&str>> {
    let Some(location) = repository.strip_prefix("rclone:") else {
        return Ok(None);
    };
    let (remote, _) = location.split_once(':').context(
        "Invalid rclone repository URL. Use `ins game init` to select a remote and backup folder.",
    )?;
    remote_root(remote)?;
    Ok(Some(remote))
}

/// Repair the configured remote without changing the repository URL or folder.
pub(super) fn ensure_configured(repository: &str) -> Result<bool> {
    ensure_configured_with(repository, &mut SystemRclone)
}

fn ensure_configured_with(repository: &str, backend: &mut impl RcloneBackend) -> Result<bool> {
    let Some(remote) = repository_remote(repository)? else {
        return Ok(true);
    };
    loop {
        let problem = match backend.list_remotes() {
            Ok(remotes) if remotes.iter().any(|name| name == remote) => return Ok(true),
            Ok(_) => format!(
                "The rclone remote '{remote}' is not configured on this device.\n\nCreate a remote named '{remote}' using the same storage account as your other devices. Your backup folder will stay unchanged: {repository}"
            ),
            Err(error) => format!("Could not read rclone configuration: {error:#}"),
        };
        if FzfWrapper::builder()
            .confirm(format!("{problem}\n\nOpen rclone configuration now? Quit rclone to return and retry launching."))
            .yes_text("Configure rclone")
            .no_text("Cancel launch")
            .confirm_dialog()?
            != crate::menu_utils::ConfirmResult::Yes
        {
            return Ok(false);
        }
        manage(backend)?;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Remote(String),
    Manage,
    Retry,
    Back,
}

impl FzfSelectable for Choice {
    fn fzf_display_text(&self) -> String {
        match self {
            Self::Remote(name) => format!(
                "{} {name}:",
                format_icon_colored(NerdFont::Cloud2, colors::SAPPHIRE)
            ),
            Self::Manage => format!(
                "{} Create or manage remotes",
                format_icon_colored(NerdFont::Settings, colors::MAUVE)
            ),
            Self::Retry => format!(
                "{} Retry",
                format_icon_colored(NerdFont::Refresh, colors::GREEN)
            ),
            Self::Back => format!("{} Back", format_back_icon()),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        let preview = PreviewBuilder::new();
        match self {
            Self::Remote(name) => preview
                .header(NerdFont::Cloud2, name)
                .text("Check access to this remote, then choose a backup folder.")
                .blank()
                .subtext("Default folder")
                .text(&format!("{name}:{DEFAULT_FOLDER}"))
                .blank()
                .subtext("Connecting another device? Match the account and folder, even if the remote has a different name here."),
            Self::Manage => preview
                .header(NerdFont::Settings, "Manage remotes")
                .text("Open rclone config to add a storage account or update an existing connection.")
                .blank()
                .subtext("Quit rclone to refresh the list and continue setup."),
            Self::Retry => preview
                .header(NerdFont::Refresh, "Retry")
                .text("Repeat the failed rclone check after fixing your connection or account settings.")
                .blank()
                .subtext("This check does not create or modify backups."),
            Self::Back => preview
                .header(NerdFont::ArrowLeft, "Back")
                .text("Return to the previous selection without saving a backup location."),
        }.build()
    }

    fn fzf_key(&self) -> String {
        match self {
            Self::Remote(name) => format!("remote:{name}"),
            Self::Manage => "manage".into(),
            Self::Retry => "retry".into(),
            Self::Back => "back".into(),
        }
    }
}

fn choose_with(backend: &mut impl RcloneBackend) -> Result<Option<String>> {
    'remotes: loop {
        let remotes = match backend.list_remotes() {
            Ok(remotes) => remotes,
            Err(error) => {
                match recovery("Could not list configured remotes", &error)? {
                    Some(Choice::Retry) => {}
                    Some(Choice::Manage) => manage(backend)?,
                    _ => return Ok(None),
                }
                continue;
            }
        };
        let header = HeaderBuilder::new(NerdFont::CloudSync, "Choose an rclone remote").subtitle(
            if remotes.is_empty() {
                "Create your first remote below."
            } else {
                "Choose an account, then a folder."
            },
        );
        let mut choices: Vec<_> = remotes.into_iter().map(Choice::Remote).collect();
        choices.extend([Choice::Manage, Choice::Back]);
        let remote = match select(header, choices)? {
            Some(Choice::Remote(remote)) => remote,
            Some(Choice::Manage) => {
                manage(backend)?;
                continue;
            }
            _ => return Ok(None),
        };

        loop {
            match backend.check_root(&remote) {
                Ok(()) => break,
                Err(error) => match recovery("Could not access the remote/account root", &error)? {
                    Some(Choice::Retry) => continue,
                    Some(Choice::Manage) => {
                        manage(backend)?;
                        // Config may rename or delete the selected remote.
                        continue 'remotes;
                    }
                    Some(Choice::Back) => continue 'remotes,
                    _ => return Ok(None),
                },
            }
        }
        return prompt_folder(&remote);
    }
}

fn manage(backend: &mut impl RcloneBackend) -> Result<()> {
    println!("Configure the storage remote/account in rclone, then quit to return here.");
    if let Err(error) = backend.configure() {
        FzfWrapper::message(&format!(
            "{error:#}\nReturning to the refreshed remote list."
        ))?;
    }
    Ok(())
}

fn recovery(title: &str, error: &anyhow::Error) -> Result<Option<Choice>> {
    let header = HeaderBuilder::new(NerdFont::CloudAlert, title)
        .subtitle(format!("{error:#}"))
        .subtitle("The repository itself has not been checked yet.");
    select(header, vec![Choice::Retry, Choice::Manage, Choice::Back])
}

fn prompt_folder(remote: &str) -> Result<Option<String>> {
    let mut query = DEFAULT_FOLDER.to_string();
    loop {
        let outcome = FzfWrapper::builder()
            .header(
                HeaderBuilder::new(NerdFont::Folder, "Choose the backup folder")
                    .field("Remote/account", format!("{remote}:"))
                    .subtitle("Use the same account and folder on every device.")
                    .subtitle("Enter a relative folder, e.g. instant-games or backups/games.")
                    .subtitle("The folder need not exist yet. Empty input uses instant-games."),
            )
            .prompt("Folder")
            .query(&query)
            .input()
            .input_dialog()?;
        match outcome {
            DialogOutcome::Cancelled => return Ok(None),
            DialogOutcome::Submitted(folder) => {
                match build_repository(remote, &folder) {
                    Ok(repository) => return Ok(Some(repository)),
                    Err(error) => FzfWrapper::message(&error.to_string())?,
                }
                query = folder;
            }
        }
    }
}

fn remote_root(remote: &str) -> Result<String> {
    ensure!(
        !remote.is_empty()
            && remote.trim() == remote
            && !remote.contains([':', '/', '\\'])
            && !remote.chars().any(char::is_control),
        "Invalid rclone remote name"
    );
    Ok(format!("{remote}:"))
}

fn parse_remotes(output: &str) -> Result<Vec<String>> {
    let mut remotes = Vec::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let remote = line
            .strip_suffix(':')
            .context("Unexpected rclone listremotes output: expected a name ending in ':'")?;
        remote_root(remote)?;
        if !remotes.iter().any(|name| name == remote) {
            remotes.push(remote.to_string());
        }
    }
    Ok(remotes)
}

fn build_repository(remote: &str, folder: &str) -> Result<String> {
    let root = remote_root(remote)?;
    // Do not silently trim/normalize names: different devices must address the
    // exact same folder, and traversal should be rejected rather than resolved.
    let folder = if folder.is_empty() {
        DEFAULT_FOLDER
    } else {
        folder
    };
    ensure!(
        folder.trim() == folder
            && !folder.contains([':', '\\'])
            && !folder.chars().any(char::is_control)
            && !folder.starts_with('~')
            && folder
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..")),
        "Use a relative folder without colons, control characters, backslashes, empty components, '.' or '..' (e.g. instant-games)."
    );
    Ok(format!("rclone:{root}{folder}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_utils::MockQueue;

    #[test]
    fn remote_choices_preview_the_destination_and_next_steps() {
        use crate::ui::text::strip_ansi;

        let remote = Choice::Remote("my drive".into());
        assert_eq!(remote.fzf_key(), "remote:my drive");
        for (choice, detail) in [
            (remote, "my drive:instant-games"),
            (Choice::Manage, "rclone config"),
            (Choice::Retry, "failed rclone check"),
            (Choice::Back, "without saving"),
        ] {
            let FzfPreview::Text(text) = choice.fzf_preview() else {
                panic!("expected preview for {choice:?}");
            };
            assert!(strip_ansi(&text).contains(detail));
        }
    }

    #[derive(Default)]
    struct FakeRclone {
        list_calls: usize,
        config_calls: usize,
        roots: Vec<String>,
        fail_list_once: bool,
        fail_root_once: bool,
        missing_remote: bool,
    }

    impl RcloneBackend for FakeRclone {
        fn list_remotes(&mut self) -> Result<Vec<String>> {
            self.list_calls += 1;
            if std::mem::take(&mut self.fail_list_once) {
                bail!("list failed");
            }
            Ok(if self.missing_remote {
                vec!["other-account".into()]
            } else {
                vec!["drive".into()]
            })
        }

        fn configure(&mut self) -> Result<()> {
            self.config_calls += 1;
            self.missing_remote = false;
            Ok(())
        }

        fn check_root(&mut self, remote: &str) -> Result<()> {
            self.roots.push(remote_root(remote)?);
            if std::mem::take(&mut self.fail_root_once) {
                bail!("offline");
            }
            Ok(())
        }
    }

    #[test]
    fn launch_repairs_the_required_remote_without_selecting_new_storage() -> Result<()> {
        let _guard = MockQueue::new().confirm_yes().guard();
        let mut backend = FakeRclone {
            missing_remote: true,
            ..Default::default()
        };
        assert!(ensure_configured_with(
            "rclone:drive:existing/backups",
            &mut backend
        )?);
        assert_eq!(backend.config_calls, 1);
        assert_eq!(backend.list_calls, 2);
        assert!(backend.roots.is_empty());
        assert_eq!(crate::menu_utils::scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    fn launch_can_cancel_a_missing_remote_without_running_rclone_config() -> Result<()> {
        let _guard = MockQueue::new().confirm_no().guard();
        let mut backend = FakeRclone {
            missing_remote: true,
            ..Default::default()
        };
        assert!(!ensure_configured_with(
            "rclone:drive:backups",
            &mut backend
        )?);
        assert_eq!(backend.config_calls, 0);
        assert!(backend.roots.is_empty());
        Ok(())
    }

    #[test]
    fn launch_with_local_storage_never_needs_rclone() -> Result<()> {
        let mut backend = FakeRclone::default();
        assert!(ensure_configured_with("/backups/games", &mut backend)?);
        assert_eq!(backend.list_calls, 0);
        assert_eq!(backend.config_calls, 0);
        Ok(())
    }

    #[test]
    fn launch_with_a_configured_remote_needs_no_dialog_or_network() -> Result<()> {
        let mut backend = FakeRclone::default();
        assert!(ensure_configured_with(
            "rclone:drive:backups",
            &mut backend
        )?);
        assert_eq!(backend.config_calls, 0);
        assert!(backend.roots.is_empty());
        Ok(())
    }

    #[test]
    fn launch_can_recover_from_unreadable_rclone_configuration() -> Result<()> {
        let _guard = MockQueue::new().confirm_yes().guard();
        let mut backend = FakeRclone {
            fail_list_once: true,
            ..Default::default()
        };
        assert!(ensure_configured_with(
            "rclone:drive:backups",
            &mut backend
        )?);
        assert_eq!(backend.config_calls, 1);
        assert_eq!(backend.list_calls, 2);
        Ok(())
    }

    #[test]
    fn repository_remote_requires_an_unambiguous_rclone_url() -> Result<()> {
        assert_eq!(
            repository_remote("rclone:my account:backups")?,
            Some("my account")
        );
        assert_eq!(repository_remote("sftp:user@host:/backups")?, None);
        assert!(repository_remote("rclone:drive").is_err());
        assert!(repository_remote("rclone::backups").is_err());
        Ok(())
    }

    #[test]
    fn parses_remotes_and_deduplicates() -> Result<()> {
        assert_eq!(
            parse_remotes("drive:\r\n\nmy account:\r\ndrive:\n")?,
            vec!["drive", "my account"]
        );
        assert!(parse_remotes("\n")?.is_empty());
        for malformed in ["drive", "drive:folder:", ":", "bad/name:", "bad\tname:"] {
            assert!(parse_remotes(malformed).is_err(), "{malformed:?}");
        }
        Ok(())
    }

    #[test]
    fn builds_default_and_nested_folders() -> Result<()> {
        assert_eq!(build_repository("drive", "")?, "rclone:drive:instant-games");
        assert_eq!(
            build_repository("my account", "backups/game saves")?,
            "rclone:my account:backups/game saves"
        );
        assert_eq!(remote_root("drive")?, "drive:");
        Ok(())
    }

    #[test]
    fn rejects_ambiguous_or_unsafe_folders() {
        for folder in [
            "/games",
            "../games",
            "games/../other",
            "./games",
            "games/.",
            "games//save",
            "games/",
            "C:games",
            "a\nb",
            "a\rb",
            "a\0b",
            "a\\b",
            "~/games",
            " ",
            " games",
        ] {
            assert!(build_repository("drive", folder).is_err(), "{folder:?}");
        }
        assert!(build_repository("drive:folder", "games").is_err());
    }

    #[test]
    fn selection_cancellation_does_not_check_root() -> Result<()> {
        let _guard = MockQueue::new().cancel_selection().guard();
        let mut backend = FakeRclone::default();
        assert_eq!(choose_with(&mut backend)?, None);
        assert!(backend.roots.is_empty());
        assert_eq!(backend.config_calls, 0);
        Ok(())
    }

    #[test]
    fn folder_cancellation_is_clean() -> Result<()> {
        let _guard = MockQueue::new().select_index(0).input_cancelled().guard();
        assert_eq!(choose_with(&mut FakeRclone::default())?, None);
        Ok(())
    }

    #[test]
    fn checks_root_not_the_backup_folder() -> Result<()> {
        let _guard = MockQueue::new()
            .select_index(0)
            .input_string("new/folder")
            .guard();
        let mut backend = FakeRclone::default();
        assert_eq!(
            choose_with(&mut backend)?,
            Some("rclone:drive:new/folder".into())
        );
        assert_eq!(backend.roots, vec!["drive:"]);
        Ok(())
    }

    #[test]
    fn management_refreshes_remotes() -> Result<()> {
        let _guard = MockQueue::new().select_index(1).cancel_selection().guard();
        let mut backend = FakeRclone::default();
        assert_eq!(choose_with(&mut backend)?, None);
        assert_eq!(backend.config_calls, 1);
        assert_eq!(backend.list_calls, 2);
        Ok(())
    }

    #[test]
    fn list_failure_can_retry() -> Result<()> {
        let _guard = MockQueue::new().select_index(0).cancel_selection().guard();
        let mut backend = FakeRclone {
            fail_list_once: true,
            ..Default::default()
        };
        assert_eq!(choose_with(&mut backend)?, None);
        assert_eq!(backend.list_calls, 2);
        Ok(())
    }

    #[test]
    fn root_failure_can_retry_or_go_back() -> Result<()> {
        let _guard = MockQueue::new()
            .select_index(0)
            .select_index(0)
            .input_string("")
            .guard();
        let mut backend = FakeRclone {
            fail_root_once: true,
            ..Default::default()
        };
        assert_eq!(
            choose_with(&mut backend)?,
            Some("rclone:drive:instant-games".into())
        );
        assert_eq!(backend.roots, vec!["drive:", "drive:"]);
        drop(_guard);

        let _guard = MockQueue::new()
            .select_index(0)
            .select_index(2)
            .cancel_selection()
            .guard();
        let mut backend = FakeRclone {
            fail_root_once: true,
            ..Default::default()
        };
        assert_eq!(choose_with(&mut backend)?, None);
        assert_eq!(backend.list_calls, 2);
        Ok(())
    }

    #[test]
    fn invalid_folder_can_be_corrected() -> Result<()> {
        let _guard = MockQueue::new()
            .select_index(0)
            .input_string("../games")
            .message_ack()
            .input_string("games")
            .guard();
        assert_eq!(
            choose_with(&mut FakeRclone::default())?,
            Some("rclone:drive:games".into())
        );
        Ok(())
    }
}
