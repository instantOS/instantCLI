//! Explicitly reconcile local saves with a repository, including repository switches.
use anyhow::{Context, Result, bail};

use crate::common::format::format_size;
use crate::game::config::{GameInstallation, InstallationsConfig, InstantGameConfig, OwnedSaves};
use crate::game::restic::snapshot_selection::{EnhancedSnapshot, SnapshotMenuEntry};
use crate::game::utils::safeguards::{PathUsage, ensure_safe_path};
use crate::game::utils::save_files::{
    SaveDirectoryInfo, format_system_time_for_display, get_save_directory_info, parse_snapshot_time,
};
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder};
use crate::restic::wrapper::Snapshot;
use crate::ui::catppuccin::{colors, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveChoice {
    Upload,
    Restore(String),
    Reselect,
    Cancel,
}

#[derive(Clone)]
struct Choice {
    icon: NerdFont,
    color: &'static str,
    label: &'static str,
    preview: FzfPreview,
    keywords: Vec<&'static str>,
    action: MenuAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MenuAction {
    Upload,
    Latest,
    History,
    Reselect,
}

impl FzfSelectable for Choice {
    fn fzf_display_text(&self) -> String {
        format!(
            "{} {}",
            format_icon_colored(self.icon, self.color),
            self.label
        )
    }

    fn fzf_key(&self) -> String {
        self.label.into()
    }

    fn fzf_search_keywords(&self) -> &[&str] {
        &self.keywords
    }

    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

pub(crate) fn choose_saves(
    installation: &GameInstallation,
    snapshots: &[Snapshot],
) -> Result<SaveChoice> {
    choose_owned_saves(
        &installation.game_name.0,
        installation.owned()?,
        snapshots,
        "",
    )
}

fn choose_owned_saves(
    game_name: &str,
    installation: &OwnedSaves,
    snapshots: &[Snapshot],
    scope: &str,
) -> Result<SaveChoice> {
    let local = get_save_directory_info(installation.save_path.as_path())?;
    let latest = snapshots.first();
    let mut header = HeaderBuilder::new(NerdFont::BackupRestore, "Choose which saves to use");
    if scope.is_empty() {
        header = header.subtitle(format!("Game: {game_name}"));
    } else {
        header = header.subtitle(scope);
    }
    let header = header.subtitle("Nothing is uploaded or restored until you select a choice.");
    loop {
        let choices = build_choices(game_name, installation, &local, snapshots);
        let action = match FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(header.clone())
            .prompt("Select")
            .responsive_layout()
            .items(choices)
            .padded()
            .select_one()?
        {
            DialogOutcome::Submitted(choice) => choice.action,
            DialogOutcome::Cancelled => return Ok(SaveChoice::Cancel),
        };
        match action {
            MenuAction::Upload => return Ok(SaveChoice::Upload),
            MenuAction::Latest => {
                return Ok(SaveChoice::Restore(
                    latest.context("No latest snapshot")?.id.clone(),
                ));
            }
            MenuAction::Reselect => return Ok(SaveChoice::Reselect),
            MenuAction::History => {
                let mut entries: Vec<_> = snapshots
                    .iter()
                    .cloned()
                    .map(|snapshot| {
                        SnapshotMenuEntry::Snapshot(EnhancedSnapshot {
                            snapshot,
                            local_save_info: Some(local.clone()),
                            game_name: game_name.into(),
                            nearest_checkpoint: installation.nearest_checkpoint.clone(),
                        })
                    })
                    .collect();
                entries.push(SnapshotMenuEntry::Back);
                let mut history_header =
                    HeaderBuilder::new(NerdFont::Clock, format!("Choose a backup for {game_name}"));
                if !scope.is_empty() {
                    history_header = history_header.subtitle(scope);
                }
                let history_header = history_header.subtitle(
                    "Selecting a snapshot replaces local saves. Escape or Back returns without changes.",
                );
                if let DialogOutcome::Submitted(SnapshotMenuEntry::Snapshot(selected)) =
                    FzfWrapper::builder()
                        .gamepad_navigation(true)
                        .header(history_header)
                        .prompt("Select")
                        .responsive_layout()
                        .items(entries)
                        .padded()
                        .select_one()?
                {
                    return Ok(SaveChoice::Restore(selected.snapshot.id));
                }
            }
        }
    }
}

fn build_choices(
    game_name: &str,
    installation: &OwnedSaves,
    local: &SaveDirectoryInfo,
    snapshots: &[Snapshot],
) -> Vec<Choice> {
    let pending = pending_snapshot_label(installation, snapshots);
    let mut choices = Vec::new();
    if local.file_count > 0 {
        choices.push(upload_choice(
            game_name,
            installation,
            local,
            snapshots,
            pending.as_deref(),
        ));
    }
    if let Some(latest) = snapshots.first() {
        choices.push(latest_restore_choice(
            game_name,
            installation,
            local,
            latest,
            pending.as_deref(),
        ));
        choices.push(history_choice(
            game_name,
            installation,
            local,
            snapshots,
            pending.as_deref(),
        ));
    }
    choices.push(reselect_choice(
        game_name,
        installation,
        local,
        pending.as_deref(),
    ));
    choices
}

fn pending_snapshot_label(installation: &OwnedSaves, snapshots: &[Snapshot]) -> Option<String> {
    installation.pending_restore.as_deref().map(|pending| {
        snapshots
            .iter()
            .find(|snapshot| snapshot.matches_id(pending))
            .map(|snapshot| snapshot.short_id.clone())
            .unwrap_or_else(|| pending.chars().take(8).collect())
    })
}

fn upload_choice(
    game_name: &str,
    installation: &OwnedSaves,
    local: &SaveDirectoryInfo,
    snapshots: &[Snapshot],
    pending_snapshot: Option<&str>,
) -> Choice {
    let pending = pending_snapshot.is_some();
    let label = if pending {
        "Accept current local files · upload now"
    } else {
        "Use local saves · upload now"
    };
    let color = if pending {
        colors::YELLOW
    } else {
        colors::GREEN
    };
    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Upload, label)
        .text(if pending {
            "Explicitly accept the local files left by the interrupted restore, back them up, and clear the incomplete-restore state."
        } else {
            "Back up the local save files and use them on this device. This becomes the newest backup and may be downloaded by other devices."
        });
    builder = append_local_state(builder, game_name, installation, local, pending_snapshot);
    builder = add_section(builder, NerdFont::Sync, colors::TEAL, "What happens")
        .bullet("Local files are uploaded to the repository as a new snapshot.")
        .bullet("Local files on this device are not modified.")
        .bullet("This device is marked as synced, so automatic sync keeps these saves.")
        .bullet("Other devices may download this snapshot; existing backups stay in history.");
    if pending {
        builder = builder
            .blank()
            .line(
                colors::YELLOW,
                Some(NerdFont::Warning),
                "Only upload if you deliberately want to keep the current files",
            )
            .subtext("They may be a partial restore.");
    } else if let Some(latest) = snapshots.first() {
        builder = builder.blank().subtext(&format!(
            "Current latest backup: {} from {} ({}).",
            format_snapshot_time(&latest.time),
            latest.hostname,
            latest.short_id
        ));
    } else {
        builder = builder
            .blank()
            .subtext("This repository has no backups yet; this will be the first snapshot.");
    }
    Choice {
        icon: NerdFont::Upload,
        color,
        label,
        preview: builder.build(),
        keywords: vec!["local", "upload", "backup", "keep", "newest"],
        action: MenuAction::Upload,
    }
}

fn latest_restore_choice(
    game_name: &str,
    installation: &OwnedSaves,
    local: &SaveDirectoryInfo,
    latest: &Snapshot,
    pending_snapshot: Option<&str>,
) -> Choice {
    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Download, "Use latest backup · restore locally")
        .text("Replace the save files on this device with the newest backup snapshot from the repository.");
    builder = add_section(builder, NerdFont::Archive, colors::MAUVE, "Latest backup")
        .field_indented("Created", &format_snapshot_time(&latest.time))
        .field_indented("Device", &latest.hostname)
        .field_indented("Snapshot", &latest.short_id);
    if let Some(summary) = &latest.summary {
        if summary.total_files_processed > 0 {
            builder = builder.field_indented("Files", &summary.total_files_processed.to_string());
        }
        if summary.total_bytes_processed > 0 {
            builder = builder.field_indented("Size", &format_size(summary.total_bytes_processed));
        }
    }
    builder = append_local_state(builder, game_name, installation, local, pending_snapshot);
    builder = builder.blank().separator();
    if local.file_count > 0 {
        builder = builder
            .line(
                colors::YELLOW,
                Some(NerdFont::Warning),
                "Existing local saves will be replaced",
            )
            .subtext("Files that are not in the backup are removed. Local changes that were never backed up will be lost.");
    } else {
        builder = builder
            .line(
                colors::GREEN,
                Some(NerdFont::Check),
                "No local save files will be overwritten",
            )
            .subtext("Restore will create the save files from this backup at the path above.");
    }
    builder = builder.subtext("Modification time and backup creation time are different measurements, not proof of game progress.");
    Choice {
        icon: NerdFont::Download,
        color: colors::BLUE,
        label: "Use latest backup · restore locally",
        preview: builder.build(),
        keywords: vec!["latest", "restore", "download", "backup", "newest"],
        action: MenuAction::Latest,
    }
}

fn history_choice(
    game_name: &str,
    installation: &OwnedSaves,
    local: &SaveDirectoryInfo,
    snapshots: &[Snapshot],
    pending_snapshot: Option<&str>,
) -> Choice {
    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Clock, "Choose a backup to restore…")
        .text("Browse the backup history, compare dates, devices and local save status, then choose a historical version to restore.");
    builder = add_section(
        builder,
        NerdFont::Archive,
        colors::MAUVE,
        "Available backups",
    )
    .field_indented("Snapshots", &snapshots.len().to_string());
    if let Some(latest) = snapshots.first() {
        builder = builder
            .field_indented("Newest", &format_snapshot_time(&latest.time))
            .field_indented("Device", &latest.hostname)
            .field_indented("Snapshot", &latest.short_id);
    }
    builder = append_local_state(builder, game_name, installation, local, pending_snapshot);
    builder = builder
        .blank()
        .separator()
        .line(
            colors::YELLOW,
            Some(NerdFont::Warning),
            "Restoring replaces local saves",
        )
        .subtext("The snapshot list marks whether local saves or a backup are newer.")
        .subtext("Backing out of the list returns here without changing any files.");
    Choice {
        icon: NerdFont::Clock,
        color: colors::PEACH,
        label: "Choose a backup to restore…",
        preview: builder.build(),
        keywords: vec!["history", "snapshot", "backup", "restore", "choose"],
        action: MenuAction::History,
    }
}

fn reselect_choice(
    game_name: &str,
    installation: &OwnedSaves,
    local: &SaveDirectoryInfo,
    pending_snapshot: Option<&str>,
) -> Choice {
    let mut builder = PreviewBuilder::new()
        .header(NerdFont::FolderOpen, "Choose a different save path…")
        .text("Return to local save path selection without uploading or restoring saves.");
    builder = append_local_state(builder, game_name, installation, local, pending_snapshot);
    let builder = builder
        .blank()
        .separator()
        .line(colors::GREEN, Some(NerdFont::Check), "No files are changed")
        .subtext("Choose this if the game stores saves somewhere other than the path above.");
    Choice {
        icon: NerdFont::FolderOpen,
        color: colors::LAVENDER,
        label: "Choose a different save path…",
        preview: builder.build(),
        keywords: vec!["path", "folder", "location", "different", "change"],
        action: MenuAction::Reselect,
    }
}

fn append_local_state(
    mut builder: PreviewBuilder,
    game_name: &str,
    installation: &OwnedSaves,
    local: &SaveDirectoryInfo,
    pending_snapshot: Option<&str>,
) -> PreviewBuilder {
    builder = add_section(builder, NerdFont::Desktop, colors::MAUVE, "This device")
        .field_indented("Game", game_name)
        .field_indented("Save path", &installation.save_path.display_string())
        .field_indented(
            "Type",
            if installation.save_path_type.is_file() {
                "File"
            } else {
                "Directory"
            },
        );
    if local.file_count > 0 {
        builder = builder
            .field_indented(
                "Local files",
                &format!("{} ({})", local.file_count, format_size(local.total_size)),
            )
            .field_indented(
                "Last modified",
                &format_system_time_for_display(local.last_modified),
            );
    } else {
        builder = builder.field_indented("Local files", "No save files found");
    }
    if let Some(pending) = pending_snapshot {
        builder = builder
            .blank()
            .line(
                colors::YELLOW,
                Some(NerdFont::Warning),
                "Previous restore did not finish",
            )
            .subtext(&format!(
                "The unfinished restore targets snapshot {pending}. Current local files may be a partial restore."
            ));
    }
    builder
}

fn add_section(
    builder: PreviewBuilder,
    icon: NerdFont,
    color: &str,
    title: &str,
) -> PreviewBuilder {
    builder
        .blank()
        .separator()
        .line(color, Some(icon), title)
        .blank()
}

fn format_snapshot_time(value: &str) -> String {
    match parse_snapshot_time(value) {
        Ok(time) => format_system_time_for_display(Some(time.into())),
        Err(_) => value.to_string(),
    }
}

/// Private setup adapter: persist the binding, then use the same owner operation.
pub(crate) fn apply_choice(
    config: &InstantGameConfig,
    installations: &mut InstallationsConfig,
    index: usize,
    choice: SaveChoice,
) -> Result<()> {
    config.validate_ownership(installations)?;
    installations.save()?;
    let id = config.owner_id(&installations.installations[index].game_name.0);
    let _lock = crate::game::save_runtime::SaveLock::owner(&id)?;
    let owner = config.resolve_owner(installations, &id)?;
    apply_owner_choice(config, &owner, choice)?;
    *installations = InstallationsConfig::load()?;
    Ok(())
}

pub(crate) fn apply_owner_choice(
    config: &InstantGameConfig,
    owner: &crate::game::ownership::SaveOwner,
    choice: SaveChoice,
) -> Result<()> {
    ensure_safe_path(owner.save_path.as_path(), PathUsage::SaveDirectory)?;
    match choice {
        SaveChoice::Upload => {
            crate::game::operations::sync::execution::publish_local_choice(owner, config)
        }
        SaveChoice::Restore(id) => {
            crate::game::operations::sync::execution::perform_restore(owner, config, &id)
        }
        SaveChoice::Cancel | SaveChoice::Reselect => bail!("No save action selected"),
    }
}

pub(crate) fn reconcile_owner(
    config: &InstantGameConfig,
    id: &crate::game::ownership::OwnerId,
) -> Result<bool> {
    let _lock = crate::game::save_runtime::SaveLock::owner(id)?;
    let local = InstallationsConfig::load()?;
    config.validate_ownership(&local)?;
    let owner = config.resolve_owner(&local, id)?;
    let snapshots = crate::game::save_runtime::fresh_snapshots(config, id)?;
    println!("{}", owner.scope());
    match choose_owned_saves(&owner.name, &owner.saves, &snapshots, &owner.scope())? {
        SaveChoice::Cancel => Ok(false),
        SaveChoice::Reselect => bail!(
            "Change this owner's save path with relocate (private saves) or group bind (shared saves), then reconcile again"
        ),
        choice => {
            apply_owner_choice(config, &owner, choice)?;
            Ok(true)
        }
    }
}

pub(crate) fn reconcile_configured_games(config: &InstantGameConfig) -> Result<bool> {
    let local = InstallationsConfig::load()?;
    config.validate_ownership(&local)?;
    let repository = config.repo.as_path().to_string_lossy().into_owned();
    for id in config.bound_owner_ids(&local) {
        let saves = local.owner_saves(&id)?;
        if (saves.pending_restore.is_some()
            || saves.needs_repository_reconciliation(&repository)
            || saves.baseline.is_none())
            && !reconcile_owner(config, &id)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::game::config::PathContentKind;
    use crate::menu_utils::MockQueue;
    use crate::ui::text::strip_ansi;

    fn snapshot(id: &str, time: &str, hostname: &str) -> Snapshot {
        Snapshot {
            time: time.into(),
            original: None,
            tree: "tree".into(),
            paths: vec!["/saves".into()],
            hostname: hostname.into(),
            username: "tester".into(),
            tags: Vec::new(),
            summary: None,
            id: id.into(),
            short_id: id.chars().take(8).collect(),
        }
    }

    fn preview_text(choice: &Choice) -> String {
        match choice.fzf_preview() {
            FzfPreview::Text(text) => strip_ansi(&text),
            other => panic!("expected a text preview, got {other:?}"),
        }
    }

    fn save_directory(temp: &tempfile::TempDir) -> Result<std::path::PathBuf> {
        // get_save_directory_info filters hidden entries (tempfile's root is
        // `.tmp…`), so the save directory must be a visible subdirectory.
        let saves = temp.path().join("saves");
        std::fs::create_dir(&saves)?;
        std::fs::write(saves.join("save"), "progress")?;
        Ok(saves)
    }

    #[test]
    fn local_choice_is_upload_not_skip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let saves = save_directory(&temp)?;
        let installation =
            GameInstallation::with_kind("test", TildePath::new(saves), PathContentKind::Directory);
        let _guard = MockQueue::new().select_index(0).guard();
        assert_eq!(choose_saves(&installation, &[])?, SaveChoice::Upload);
        Ok(())
    }

    #[test]
    fn escape_does_not_choose_local_or_restore() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let installation = GameInstallation::with_kind(
            "test",
            TildePath::new(temp.path().into()),
            PathContentKind::Directory,
        );
        let _guard = MockQueue::new().cancel_selection().guard();
        assert_eq!(choose_saves(&installation, &[])?, SaveChoice::Cancel);
        Ok(())
    }

    #[test]
    fn choices_have_icons_and_contextual_previews() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let saves = save_directory(&temp)?;
        let installation =
            OwnedSaves::new(TildePath::new(saves.clone()), PathContentKind::Directory);
        let local = get_save_directory_info(&saves)?;
        let snapshots = vec![snapshot(
            "abcdef0123456789",
            "2026-12-27T12:00:00Z",
            "laptop",
        )];

        let choices = build_choices("Test Game", &installation, &local, &snapshots);
        assert_eq!(choices.len(), 4);

        for (action, icon, color) in [
            (MenuAction::Upload, NerdFont::Upload, colors::GREEN),
            (MenuAction::Latest, NerdFont::Download, colors::BLUE),
            (MenuAction::History, NerdFont::Clock, colors::PEACH),
            (MenuAction::Reselect, NerdFont::FolderOpen, colors::LAVENDER),
        ] {
            let choice = choices
                .iter()
                .find(|choice| choice.action == action)
                .expect("all choices are present");
            assert!(
                choice
                    .fzf_display_text()
                    .contains(&format_icon_colored(icon, color)),
                "{action:?} row is missing its icon badge: {:?}",
                strip_ansi(&choice.fzf_display_text())
            );
        }

        let upload = preview_text(
            choices
                .iter()
                .find(|choice| choice.action == MenuAction::Upload)
                .unwrap(),
        );
        for expected in [
            "Use local saves · upload now",
            "What happens",
            "This device",
            "Test Game",
            "Local files:",
            "8 B",
            "Current latest backup",
            "laptop",
            "abcdef01",
            "existing backups stay in",
        ] {
            assert!(
                upload.contains(expected),
                "{expected:?} missing from upload preview:\n{upload}"
            );
        }

        let latest = preview_text(
            choices
                .iter()
                .find(|choice| choice.action == MenuAction::Latest)
                .unwrap(),
        );
        for expected in [
            "Use latest backup · restore locally",
            "Latest backup",
            "Created:",
            "Device:",
            "laptop",
            "Snapshot:",
            "abcdef01",
            "This device",
            "Local files:",
            "8 B",
            "Existing local saves will be replaced",
            "Local changes that were never",
            "backed up will be lost.",
            "proof of game progress",
        ] {
            assert!(
                latest.contains(expected),
                "{expected:?} missing from latest restore preview:\n{latest}"
            );
        }

        let history = preview_text(
            choices
                .iter()
                .find(|choice| choice.action == MenuAction::History)
                .unwrap(),
        );
        for expected in [
            "Choose a backup to restore…",
            "Available backups",
            "Snapshots: 1",
            "Restoring replaces local saves",
            "Backing out of the list returns here without changing any files.",
        ] {
            assert!(
                history.contains(expected),
                "{expected:?} missing from history preview:\n{history}"
            );
        }

        let reselect = preview_text(
            choices
                .iter()
                .find(|choice| choice.action == MenuAction::Reselect)
                .unwrap(),
        );
        for expected in [
            "Choose a different save path…",
            "Return to local save path selection",
            "No files are changed",
        ] {
            assert!(
                reselect.contains(expected),
                "{expected:?} missing from reselect preview:\n{reselect}"
            );
        }
        Ok(())
    }

    #[test]
    fn pending_restore_is_called_out_in_previews() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let saves = save_directory(&temp)?;
        let mut installation =
            OwnedSaves::new(TildePath::new(saves.clone()), PathContentKind::Directory);
        installation.pending_restore = Some("abcdef0123456789".into());
        let local = get_save_directory_info(&saves)?;
        let snapshots = vec![snapshot(
            "abcdef0123456789",
            "2026-12-27T12:00:00Z",
            "laptop",
        )];

        let choices = build_choices("Test Game", &installation, &local, &snapshots);
        let upload = choices
            .iter()
            .find(|choice| choice.action == MenuAction::Upload)
            .expect("pending restores still offer accepting local files");
        assert_eq!(upload.label, "Accept current local files · upload now");
        assert!(
            upload
                .fzf_display_text()
                .contains(&format_icon_colored(NerdFont::Upload, colors::YELLOW))
        );
        let upload_preview = preview_text(upload);
        for expected in [
            "Previous restore did not finish",
            "snapshot abcdef01",
            "may be a partial restore",
            "Only upload if you deliberately want to keep the current files",
        ] {
            assert!(
                upload_preview.contains(expected),
                "{expected:?} missing from upload preview:\n{upload_preview}"
            );
        }

        let latest = preview_text(
            choices
                .iter()
                .find(|choice| choice.action == MenuAction::Latest)
                .unwrap(),
        );
        assert!(latest.contains("Previous restore did not finish"));
        Ok(())
    }

    #[test]
    fn missing_local_saves_skip_upload_and_describe_restore_creation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let saves = temp.path().join("saves");
        std::fs::create_dir(&saves)?;
        let installation =
            OwnedSaves::new(TildePath::new(saves.clone()), PathContentKind::Directory);
        let local = get_save_directory_info(&saves)?;
        let snapshots = vec![snapshot(
            "abcdef0123456789",
            "2026-12-27T12:00:00Z",
            "laptop",
        )];

        let choices = build_choices("Test Game", &installation, &local, &snapshots);
        assert_eq!(choices.len(), 3);
        assert!(
            !choices
                .iter()
                .any(|choice| choice.action == MenuAction::Upload)
        );

        let latest = preview_text(
            choices
                .iter()
                .find(|choice| choice.action == MenuAction::Latest)
                .unwrap(),
        );
        for expected in [
            "No local save files will be overwritten",
            "No save files found",
            "Restore will create the save files from this backup",
        ] {
            assert!(
                latest.contains(expected),
                "{expected:?} missing from latest restore preview:\n{latest}"
            );
        }
        Ok(())
    }
}
