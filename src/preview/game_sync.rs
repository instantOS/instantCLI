use anyhow::{Context, Result};

use crate::common::format::format_size;
use crate::game::config::{InstallationsConfig, InstantGameConfig};
use crate::game::operations::sync::{SyncAction, SyncPreview, preview_sync_state};
use crate::game::ownership::{OwnerId, SaveOwner};
use crate::game::utils::save_files::{
    format_system_time_for_display, get_save_directory_info, parse_snapshot_time,
};
use crate::preview::PreviewContext;
use crate::restic::wrapper::Snapshot;
use crate::ui::catppuccin::colors;
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewWriter;

pub(crate) fn render_game_sync_preview_streaming(ctx: &PreviewContext) -> Result<()> {
    let mut writer = PreviewWriter::streaming();
    if let Err(error) = render_game_sync_preview_impl(ctx, &mut writer) {
        writer
            .blank()
            .line(
                colors::YELLOW,
                Some(NerdFont::Warning),
                "Sync preview unavailable",
            )
            .subtext(&format!("{error:#}"));
    }
    Ok(())
}

fn render_game_sync_preview_impl(ctx: &PreviewContext, writer: &mut PreviewWriter) -> Result<()> {
    let game_name = ctx.key().context("No game selected")?;
    let config = InstantGameConfig::load().context("Failed to load game configuration")?;
    let installations =
        InstallationsConfig::load().context("Failed to load installations configuration")?;
    let owner = config.resolve_owner(&installations, &config.owner_id(game_name))?;

    writer.header(NerdFont::CloudSync, &format!("Sync Now: {game_name}"));

    if matches!(owner.id, OwnerId::Group(_)) {
        writer
            .field("Shared group", &owner.name)
            .field("Games", &owner.members.join(", "));
    }

    writer
        .line(colors::MAUVE, Some(NerdFont::Desktop), "Local Saves")
        .blank()
        .field_indented("Path", &owner.save_path.display_string())
        .field_indented(
            "Type",
            if owner.save_path_type.is_file() {
                "File"
            } else {
                "Directory"
            },
        );

    match get_save_directory_info(owner.save_path.as_path()) {
        Ok(info) if info.file_count > 0 => {
            writer
                .field_indented("Files", &info.file_count.to_string())
                .field_indented("Size", &format_size(info.total_size))
                .field_indented(
                    "Modified",
                    &format_system_time_for_display(info.last_modified),
                );
        }
        Ok(_) => {
            writer.field_indented("Files", "No save files found");
        }
        Err(error) => {
            writer
                .field_indented("Files", "Unable to scan")
                .subtext(&format!("{error:#}"));
        }
    }

    if let Some(pending) = &owner.pending_restore {
        writer.blank().line(
            colors::YELLOW,
            Some(NerdFont::Warning),
            &format!(
                "An interrupted restore of snapshot {} will be completed by the next sync.",
                short_snapshot_id(pending, &[])
            ),
        );
    }
    if owner.needs_repository_reconciliation(&config.repo.as_path().to_string_lossy()) {
        writer.blank().line(
            colors::RED,
            Some(NerdFont::Warning),
            "The backup repository changed. Finish game setup before syncing.",
        );
    }

    // The header and local stats are already visible above while this runs.
    writer
        .blank()
        .line(colors::MAUVE, Some(NerdFont::Archive), "Backup Status")
        .blank();

    match preview_sync_state(&owner, &config) {
        Ok(preview) => render_backup_status(writer, &owner, &preview),
        Err(error) => {
            writer
                .line(
                    colors::YELLOW,
                    Some(NerdFont::Warning),
                    "Status unavailable",
                )
                .subtext(&format!("{error:#}"));
        }
    }

    writer.blank().separator().blank();
    writer.field("Repository", &config.repo.as_path().to_string_lossy());
    if let Some(checkpoint_time) = &owner.checkpoint_time {
        writer.field("Checkpoint", &format_snapshot_time(checkpoint_time));
    }
    writer
        .blank()
        .subtext("A sync compares save contents; timestamps above are informational only.");

    Ok(())
}

fn render_backup_status(writer: &mut PreviewWriter, owner: &SaveOwner, preview: &SyncPreview) {
    match preview.snapshots.first() {
        Some(latest) => {
            let last_synced = owner
                .baseline
                .as_ref()
                .and_then(|baseline| baseline.remote_head.as_deref())
                .map(|head| {
                    match preview
                        .snapshots
                        .iter()
                        .find(|snapshot| snapshot.matches_id(head))
                    {
                        Some(synced) => format_snapshot_time(&synced.time),
                        None => short_snapshot_id(head, &preview.snapshots),
                    }
                })
                .unwrap_or_else(|| "Never".to_string());

            writer
                .field_indented("Latest snapshot", &format_snapshot_time(&latest.time))
                .field_indented("Snapshots", &preview.snapshots.len().to_string())
                .field_indented("Last synced here", &last_synced)
                .field_indented("Snapshot ID", &latest.short_id);
        }
        None => {
            writer.field_indented("Latest snapshot", "None yet");
        }
    }

    writer.blank();
    let presentation = present_action(&preview.action, &preview.snapshots);
    writer
        .line(
            presentation.color,
            Some(presentation.icon),
            &presentation.title,
        )
        .subtext(presentation.detail);
}

struct ActionPresentation {
    color: &'static str,
    icon: NerdFont,
    title: String,
    detail: &'static str,
}

fn present_action(action: &SyncAction, snapshots: &[Snapshot]) -> ActionPresentation {
    match action {
        SyncAction::NoActionNeeded => ActionPresentation {
            color: colors::GREEN,
            icon: NerdFont::Check,
            title: "Next sync: already in sync".to_string(),
            detail: "Local saves match the latest backup.",
        },
        SyncAction::CreateBackup(_) => ActionPresentation {
            color: colors::GREEN,
            icon: NerdFont::Upload,
            title: "Next sync: upload local saves".to_string(),
            detail: "Local saves changed since the last sync.",
        },
        SyncAction::RestoreFromSnapshot(id) => ActionPresentation {
            color: colors::BLUE,
            icon: NerdFont::Download,
            title: format!(
                "Next sync: restore snapshot {}",
                short_snapshot_id(id, snapshots)
            ),
            detail: "The backup will replace saves on this device.",
        },
        SyncAction::AcknowledgeSnapshot { id, .. } => ActionPresentation {
            color: colors::BLUE,
            icon: NerdFont::CloudCheck,
            title: format!(
                "Next sync: record snapshot {}",
                short_snapshot_id(id, snapshots)
            ),
            detail: "Local saves already match this backup; only sync bookkeeping changes.",
        },
        SyncAction::ResolveNewest => ActionPresentation {
            color: colors::YELLOW,
            icon: NerdFont::Sync,
            title: "Next sync: reconcile save versions".to_string(),
            detail: "Local and backup versions both changed; the newest one wins.",
        },
    }
}

fn format_snapshot_time(value: &str) -> String {
    match parse_snapshot_time(value) {
        Ok(time) => format_system_time_for_display(Some(time.into())),
        Err(_) => value.to_string(),
    }
}

fn short_snapshot_id(id: &str, snapshots: &[Snapshot]) -> String {
    snapshots
        .iter()
        .find(|snapshot| snapshot.matches_id(id))
        .map(|snapshot| snapshot.short_id.clone())
        .unwrap_or_else(|| id.chars().take(8).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sync_action_has_a_user_facing_plan() {
        let actions = [
            SyncAction::NoActionNeeded,
            SyncAction::CreateBackup("local".to_string()),
            SyncAction::RestoreFromSnapshot("0123456789abcdef".to_string()),
            SyncAction::AcknowledgeSnapshot {
                id: "fedcba9876543210".to_string(),
                content: "local".to_string(),
            },
            SyncAction::ResolveNewest,
        ];

        for action in actions {
            let presentation = present_action(&action, &[]);
            assert!(presentation.title.starts_with("Next sync:"));
            assert!(!presentation.detail.is_empty());
        }
    }

    #[test]
    fn snapshot_ids_fall_back_to_the_first_eight_characters() {
        assert_eq!(short_snapshot_id("0123456789abcdef", &[]), "01234567");
        assert_eq!(short_snapshot_id("short", &[]), "short");
    }
}
