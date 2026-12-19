//! Data used by the setup picker: source scanning, history matching, and the
//! rows/status of one frame. Nothing here renders or mutates game state.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, bounded};

use crate::game::config::{DiscoveryLink, InstallationsConfig, InstantGameConfig};
use crate::game::games::discover::{DiscoveredGameRecord, stream_setup_games};
use crate::game::platforms::discovery::DiscoveryLaunchHint;
use crate::menu_utils::{ChoiceFrame, ChoiceRow, FzfSelectable, styled_separator_label};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored, format_with_color};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::{FzfPreview, PreviewBuilder};

use crate::game::setup::catalog::{
    Evidence, Histories, discovery_key, evidence, steam_id, title_words,
};
use crate::game::setup::restic::SnapshotOverview;
use crate::game::setup::{CandidateCategory, CandidateCollector, SetupCandidate};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::sort::{GameSource, SetupSort, sort_by_source};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Local(String),
    Existing(String),
    Manual,
    Scan,
    Retry,
    ToggleHidden,
    Sort,
    Heading,
    Back,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) preview: FzfPreview,
    pub(super) action: Action,
    selectable: bool,
}

impl FzfSelectable for Row {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_key(&self) -> String {
        self.id.clone()
    }
    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
    fn fzf_is_selectable(&self) -> bool {
        self.selectable
    }
}

fn action(id: &str, label: impl Into<String>, help: &str, action: Action) -> Row {
    Row {
        id: id.into(),
        label: label.into(),
        preview: FzfPreview::Text(help.into()),
        action,
        selectable: true,
    }
}

fn section(id: &str, label: &str) -> Row {
    Row {
        id: id.into(),
        label: styled_separator_label(label),
        preview: FzfPreview::None,
        action: Action::Heading,
        selectable: false,
    }
}

fn status_line(icon: NerdFont, color: &str, text: &str) -> String {
    format_with_color(&format!("{} {text}", char::from(icon)), color)
}

fn meta_icon(icon: NerdFont, color: &str) -> String {
    format_with_color(&char::from(icon).to_string(), color)
}

fn meta_icon_count(icon: NerdFont, color: &str, count: usize) -> String {
    format_with_color(&format!("{} {count}", char::from(icon)), color)
}

pub(super) fn platform_icon(platform: &str) -> (NerdFont, &'static str) {
    match platform.to_ascii_lowercase().as_str() {
        "steam" => (NerdFont::Steam, colors::SAPPHIRE),
        "wine" | "proton" | "faugus" => (NerdFont::Wine, colors::MAUVE),
        "switch" | "lichii" => (NerdFont::NintendoSwitch, colors::RED),
        "ps1" | "ps2" | "psp" | "playstation" => (NerdFont::PlayStation, colors::BLUE),
        "xbox" => (NerdFont::Xbox, colors::GREEN),
        "3ds" | "ds" | "gameboy" => (NerdFont::NintendoGameboy, colors::PEACH),
        "wii" => (NerdFont::NintendoWii, colors::MAUVE),
        "wii u" | "wiiu" => (NerdFont::NintendoWiiU, colors::MAUVE),
        _ => (NerdFont::Gamepad, colors::MAUVE),
    }
}

/// Keep the metadata icons aligned without hiding the full name: truncate the
/// visible name column and leave the complete name in the preview.
fn fit_name(name: &str, width: usize) -> String {
    if name.width() <= width {
        return format!("{name}{}", " ".repeat(width - name.width()));
    }
    let mut fitted = String::new();
    let mut used = 0;
    for character in name.chars() {
        let character_width = character.width().unwrap_or(0);
        if used + character_width > width.saturating_sub(1) {
            break;
        }
        fitted.push(character);
        used += character_width;
    }
    fitted.push('…');
    let used = fitted.width();
    fitted.push_str(&" ".repeat(width.saturating_sub(used)));
    fitted
}

pub(super) struct GameRow {
    id: String,
    pub(super) name: String,
    pub(super) source: GameSource,
    badge: NerdFont,
    badge_color: &'static str,
    meta: String,
    preview: FzfPreview,
    action: Action,
}

const NAME_COLUMN_MAX: usize = 32;

#[derive(Clone)]
pub(super) struct LocalScan {
    games: Arc<Mutex<Vec<DiscoveredGameRecord>>>,
    pub(super) changed: Receiver<()>,
    pub(super) finished: Receiver<()>,
    pub(super) error: Arc<OnceLock<String>>,
}

impl LocalScan {
    pub(super) fn start(path: Option<String>, use_cache: bool) -> Result<Self> {
        let games = Arc::new(Mutex::new(Vec::new()));
        let error = Arc::new(OnceLock::new());
        let (notify, changed) = bounded(1);
        let (finished_sender, finished) = bounded(0);
        let found = games.clone();
        let failure = error.clone();
        std::thread::Builder::new()
            .name("game-local-discovery".into())
            .spawn(move || {
                let result = stream_setup_games(path.as_deref(), use_cache, |game| {
                    found.lock().expect("local games lock poisoned").push(game);
                    let _ = notify.try_send(());
                    Ok(())
                });
                if let Err(error) = result {
                    let _ = failure.set(format!("{error:#}"));
                }
                drop(finished_sender);
            })
            .context("Failed to start local discovery")?;
        Ok(Self {
            games,
            changed,
            finished,
            error,
        })
    }

    #[cfg(test)]
    pub(super) fn idle() -> Self {
        Self::with_records(Vec::new())
    }

    #[cfg(test)]
    pub(super) fn with_records(records: Vec<DiscoveredGameRecord>) -> Self {
        let (_notify, changed) = bounded(0);
        let (_finished, finished) = bounded(0);
        Self {
            games: Arc::new(Mutex::new(records)),
            changed,
            finished,
            error: Arc::new(OnceLock::new()),
        }
    }

    pub(super) fn records(&self) -> Vec<DiscoveredGameRecord> {
        self.games
            .lock()
            .expect("local games lock poisoned")
            .clone()
    }
}

pub(super) fn linked_name<'a>(
    local: &DiscoveredGameRecord,
    links: &'a [DiscoveryLink],
    repository: &str,
) -> Option<&'a str> {
    let key = discovery_key(local);
    links
        .iter()
        .find(|link| link.repository == repository && link.discovery_key == key)
        .map(|link| link.game_name.as_str())
}

pub(super) fn matches<'a>(
    name: &str,
    local: Option<&DiscoveredGameRecord>,
    installations: &InstallationsConfig,
    repository: &str,
    histories: &'a Histories,
) -> Vec<(&'a str, &'a SnapshotOverview, Evidence)> {
    let words = title_words(name);
    let steam = local.and_then(steam_id);
    let linked = if let Some(local) = local {
        linked_name(local, &installations.discovery_links, repository)
    } else {
        // Manual entry has no discovered unique key. A confirmed manual link
        // remembers the normalized title, which is the same identity later.
        let key = format!("manual:{}", words.join(" "));
        installations
            .discovery_links
            .iter()
            .find(|link| link.repository == repository && link.discovery_key == key)
            .map(|link| link.game_name.as_str())
    };
    // Precompute each history's words once; the picker rebuilds this list for
    // every discovery update.
    let indexed: Vec<_> = histories
        .iter()
        .map(|(name, history)| (name.as_str(), title_words(name), history))
        .collect();
    let mut matched: Vec<_> = indexed
        .into_iter()
        .filter_map(|(name, history_words, history)| {
            let strength = evidence(&words, steam, linked, name, &history_words, history)?;
            Some((name, history, strength))
        })
        .collect();
    matched.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            .then_with(|| a.0.cmp(b.0))
    });
    matched
}

pub(super) fn trusted_match<'a>(
    matched: &[(&'a str, &SnapshotOverview, Evidence)],
) -> Option<&'a str> {
    let &(name, _, strength) = matched.first()?;
    if strength == Evidence::Linked
        || strength == Evidence::Steam
            && matched
                .iter()
                .filter(|(_, _, strength)| *strength == Evidence::Steam)
                .count()
                == 1
            && matched
                .iter()
                .filter(|(_, history, _)| !history.steam_ids.is_empty())
                .count()
                == 1
    {
        Some(name)
    } else {
        None
    }
}

pub(super) struct FrameInput<'a> {
    pub config: &'a InstantGameConfig,
    pub installations: &'a InstallationsConfig,
    pub local: &'a LocalScan,
    pub repo_result: Option<&'a std::result::Result<Histories, String>>,
    pub cached: Option<&'a Histories>,
    pub repo_key: &'a str,
    pub scanning_directory: bool,
    pub hide_existing: bool,
    pub sort: SetupSort,
    pub discovery_finished: bool,
}

pub(super) fn frame(input: FrameInput<'_>) -> ChoiceFrame<Row> {
    let empty = Histories::new();
    let histories = input
        .repo_result
        .and_then(|result| result.as_ref().ok())
        .or(input.cached)
        .unwrap_or(&empty);
    let candidates =
        CandidateCollector::new(input.config, input.installations, histories).collect();
    let pending: HashSet<_> = candidates
        .iter()
        .map(|candidate| candidate.name.as_str())
        .collect();
    let records = input.local.records();

    let (related, mut games) = local_rows(
        records
            .iter()
            .filter(|game| !input.hide_existing || !game.existing),
        input.installations,
        input.repo_key,
        histories,
        &pending,
    );
    games.extend(history_rows(candidates, &related));

    let mut rows = action_rows(matches!(input.repo_result, Some(Err(_))));
    rows.extend(game_section(games, input.sort));

    ChoiceFrame {
        rows: rows
            .into_iter()
            .map(|row| ChoiceRow::new(row.id.clone(), row))
            .collect(),
        status: Some(status(&input)),
    }
}

fn action_rows(repository_failed: bool) -> Vec<Row> {
    let mut rows = vec![
        action(
            "scan",
            format!(
                "{} Scan a directory…",
                format_icon_colored(NerdFont::FolderOpen, colors::TEAL)
            ),
            "Look for games or saves in another library or Wine prefix.",
            Action::Scan,
        ),
        action(
            "manual",
            format!(
                "{} Enter a game manually…",
                format_icon_colored(NerdFont::Edit, colors::BLUE)
            ),
            "Enter a game name and check for backup matches.",
            Action::Manual,
        ),
        action(
            "back",
            format!("{} Back", format_back_icon()),
            "Leave this list.",
            Action::Back,
        ),
    ];
    if repository_failed {
        rows.insert(
            0,
            action(
                "retry",
                format!(
                    "{} Retry repository check",
                    format_icon_colored(NerdFont::Refresh, colors::PEACH)
                ),
                "Ask Restic for up-to-date backup information.",
                Action::Retry,
            ),
        );
    }
    rows
}

fn local_rows<'a>(
    records: impl IntoIterator<Item = &'a DiscoveredGameRecord>,
    installations: &InstallationsConfig,
    repo_key: &str,
    histories: &Histories,
    pending: &HashSet<&str>,
) -> (HashMap<String, usize>, Vec<GameRow>) {
    let mut related = HashMap::new();
    let mut rows = Vec::new();
    for game in records {
        if game
            .tracked_name
            .as_deref()
            .is_some_and(|name| !pending.contains(name))
        {
            continue;
        }
        let matched = matches(&game.name, Some(game), installations, repo_key, histories);
        let tracked = game
            .tracked_name
            .as_deref()
            .filter(|name| pending.contains(name));
        let trusted = tracked.or_else(|| trusted_match(&matched));
        let proposed = trusted.or_else(|| (matched.len() == 1).then(|| matched[0].0));
        if let Some(name) = proposed {
            *related.entry(name.to_string()).or_insert(0) += 1;
        }
        rows.push(local_row(
            game,
            proposed,
            matched.len(),
            trusted.is_some(),
            histories,
        ));
    }
    (related, rows)
}

fn local_row(
    game: &DiscoveredGameRecord,
    proposed: Option<&str>,
    match_count: usize,
    trusted: bool,
    histories: &Histories,
) -> GameRow {
    let (platform, platform_color) = platform_icon(&game.platform_short);
    let mut meta = meta_icon(platform, platform_color);
    let preview = PreviewBuilder::new()
        .header(NerdFont::Gamepad, &game.name)
        .line(
            platform_color,
            Some(platform),
            &format!("Found on this device: {}", game.platform),
        );
    let mut preview = local_details(preview, game);

    if let Some(name) = proposed {
        if let Some(history) = histories.get(name) {
            let color = if trusted {
                colors::GREEN
            } else {
                colors::YELLOW
            };
            meta.push(' ');
            meta.push_str(&meta_icon(NerdFont::BackupRestore, color));
            preview = preview.line(
                color,
                Some(NerdFont::BackupRestore),
                if trusted {
                    "Backup history available"
                } else {
                    "Possible backup history"
                },
            );
            preview = preview
                .blank()
                .separator()
                .blank()
                .field(
                    if trusted {
                        "Backup history"
                    } else {
                        "Possible backup history"
                    },
                    name,
                )
                .field("Snapshots", &history.snapshot_count.to_string());
            if let Some(time) = history.latest_snapshot_time.as_deref().and_then(|time| {
                crate::game::setup::restic::format_snapshot_timestamp(
                    time,
                    history.latest_snapshot_host.as_deref(),
                )
            }) {
                preview = preview.field("Latest backup", &time);
            }
            if !history.hosts.is_empty() {
                preview = preview.field(
                    "Devices",
                    &history
                        .hosts
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
        } else {
            meta.push(' ');
            meta.push_str(&meta_icon(NerdFont::Link, colors::BLUE));
            preview = preview
                .line(colors::BLUE, Some(NerdFont::Link), "Linked game entry")
                .field("Game entry", name);
        }
    } else if match_count > 1 {
        meta.push(' ');
        meta.push_str(&meta_icon_count(
            NerdFont::BackupRestore,
            colors::YELLOW,
            match_count,
        ));
        preview = preview
            .line(
                colors::YELLOW,
                Some(NerdFont::BackupRestore),
                "Multiple possible backup histories",
            )
            .blank()
            .field(
                "Possible backups",
                &format!("{match_count} similar backup histories; select to compare them"),
            );
    }

    GameRow {
        id: format!("local:{:?}", game.unique_key),
        name: game.name.clone(),
        source: GameSource::Local,
        badge: NerdFont::Gamepad,
        badge_color: colors::MAUVE,
        meta,
        preview: preview.text("Select to review the setup choices.").build(),
        action: Action::Local(game.unique_key.clone()),
    }
}

pub(super) fn local_details(
    mut preview: PreviewBuilder,
    game: &DiscoveredGameRecord,
) -> PreviewBuilder {
    match &game.launch_hint {
        Some(DiscoveryLaunchHint::Emulator {
            platform, source, ..
        }) => {
            preview = preview.field(
                "Emulator",
                &format!("{} ({})", platform.name(), source.label()),
            );
        }
        Some(DiscoveryLaunchHint::Steam { app_id }) => {
            preview = preview.field("Steam app ID", &app_id.to_string());
        }
        _ => {}
    }
    if let Some(title_id) = &game.title_id {
        preview = preview.field("Title ID", title_id);
    }
    if let Some(prefix) = &game.prefix_path {
        preview = preview.field("Wine prefix", prefix);
    }
    if let Some(path) = &game.game_path {
        if let Some(extension) = Path::new(path).extension().and_then(|ext| ext.to_str()) {
            preview = preview.field("Game file format", &extension.to_ascii_uppercase());
        }
        preview = preview.field("Local game", path);
    }
    if let Some(path) = &game.save_path {
        preview = preview.field("Local saves", path);
    }
    if let Some(name) = &game.tracked_name {
        preview = preview.field("Tracked as", name);
    }
    preview
}

fn history_rows(candidates: Vec<SetupCandidate>, related: &HashMap<String, usize>) -> Vec<GameRow> {
    candidates
        .into_iter()
        .filter(|candidate| related.get(candidate.name.as_str()) != Some(&1))
        .map(history_row)
        .collect()
}

fn history_row(candidate: SetupCandidate) -> GameRow {
    let snapshot_count = candidate
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.snapshot_count);
    let meta = match candidate.category {
        CandidateCategory::MissingInstallation => snapshot_count
            .map(|count| meta_icon_count(NerdFont::BackupRestore, colors::BLUE, count))
            .unwrap_or_default(),
        CandidateCategory::MissingDependencies => meta_icon_count(
            candidate.category.icon(),
            candidate.category.color(),
            candidate.missing_dependencies.len(),
        ),
        CandidateCategory::SnapshotWithoutGame => {
            meta_icon_count(NerdFont::Clock, colors::BLUE, snapshot_count.unwrap_or(0))
        }
        CandidateCategory::InstallationWithoutGame => String::new(),
    };
    GameRow {
        id: format!("history:{:?}", candidate.name),
        name: candidate.name.clone(),
        source: GameSource::Repository,
        badge: candidate.category.icon(),
        badge_color: candidate.category.color(),
        meta,
        preview: candidate.preview(),
        action: Action::Existing(candidate.name),
    }
}

fn game_section(mut games: Vec<GameRow>, sort: SetupSort) -> Vec<Row> {
    sort_by_source(&mut games, sort);
    let name_width = games
        .iter()
        .map(|game| game.name.width())
        .max()
        .unwrap_or(0)
        .min(NAME_COLUMN_MAX);
    let mut rows = vec![section("section:games", "Games")];
    rows.extend(games.into_iter().map(|game| {
        let rest = if game.meta.is_empty() {
            game.name
        } else {
            format!("{}  {}", fit_name(&game.name, name_width), game.meta)
        };
        Row {
            id: game.id,
            label: format!(
                "{} {rest}",
                format_icon_colored(game.badge, game.badge_color)
            ),
            preview: game.preview,
            action: game.action,
            selectable: true,
        }
    }));
    rows
}

fn status(input: &FrameInput<'_>) -> String {
    let mut status = match input.repo_result {
        Some(Ok(_)) => status_line(NerdFont::CheckCircle, colors::GREEN, "Repository checked."),
        Some(Err(_)) if input.cached.is_some() => status_line(
            NerdFont::Warning,
            colors::YELLOW,
            "Could not check the repository · showing cached backups.",
        ),
        Some(Err(_)) => status_line(
            NerdFont::Warning,
            colors::YELLOW,
            "Could not check the repository · backup status unknown.",
        ),
        None if input.cached.is_some() => status_line(
            NerdFont::Refresh,
            colors::BLUE,
            "Checking repository · showing cached backups.",
        ),
        None => status_line(
            NerdFont::Refresh,
            colors::BLUE,
            "Checking repository for backups…",
        ),
    };
    if !input.discovery_finished {
        status.push_str("  ");
        status.push_str(&if input.scanning_directory {
            status_line(NerdFont::FolderOpen, colors::TEAL, "Scanning directory…")
        } else {
            status_line(NerdFont::Search, colors::BLUE, "Looking for local games…")
        });
    } else if input.local.error.get().is_some() {
        status.push_str("  ");
        status.push_str(&status_line(
            NerdFont::Warning,
            colors::YELLOW,
            "Local discovery could not finish.",
        ));
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn fitted_names_reserve_a_stable_metadata_column() {
        assert_eq!(fit_name("Short", 8), "Short   ");
        let truncated = fit_name("A very long game name", 10);
        assert_eq!(truncated.width(), 10);
        assert!(truncated.ends_with('…'));
    }

    #[test]
    fn platform_icons_match_their_sources() {
        assert_eq!(platform_icon("Steam").0, NerdFont::Steam);
        assert_eq!(platform_icon("Wine").0, NerdFont::Wine);
        assert_eq!(platform_icon("Switch").0, NerdFont::NintendoSwitch);
        assert_eq!(platform_icon("PS2").0, NerdFont::PlayStation);
        assert_eq!(platform_icon("3DS").0, NerdFont::NintendoGameboy);
    }
}
