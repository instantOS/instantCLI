//! Data used by the setup picker: source scanning, history matching, and the
//! rows/status of one frame. Nothing here renders or mutates game state.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, bounded};

use crate::game::config::{InstallationsConfig, InstantGameConfig};
use crate::game::games::discover::{DiscoveredGameRecord, stream_setup_games};
use crate::menu_utils::{ChoiceFrame, ChoiceRow, FzfSelectable};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::{FzfPreview, PreviewBuilder};

use crate::game::setup::CandidateCollector;
use crate::game::setup::catalog::{
    Evidence, Histories, discovery_key, evidence, steam_id, title_words,
};
use crate::game::setup::restic::SnapshotOverview;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Action {
    Local(String),
    Existing(String),
    Manual,
    Scan,
    Retry,
    Back,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) preview: FzfPreview,
    pub(super) action: Action,
}

impl FzfSelectable for Row {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

fn action(id: &str, label: &str, help: &str, action: Action) -> Row {
    Row {
        id: id.into(),
        label: label.into(),
        preview: FzfPreview::Text(help.into()),
        action,
    }
}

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

    pub(super) fn records(&self) -> Vec<DiscoveredGameRecord> {
        self.games
            .lock()
            .expect("local games lock poisoned")
            .clone()
    }
}

pub(super) fn linked_name<'a>(
    local: &DiscoveredGameRecord,
    installations: &'a InstallationsConfig,
    repository: &str,
) -> Option<&'a str> {
    let key = discovery_key(local);
    installations
        .discovery_links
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
        linked_name(local, installations, repository)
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
    pub discovery_finished: bool,
}

pub(super) fn frame(input: FrameInput<'_>) -> ChoiceFrame<Row> {
    let FrameInput {
        config,
        installations,
        local,
        repo_result,
        cached,
        repo_key,
        scanning_directory,
        discovery_finished,
    } = input;
    let empty = Histories::new();
    let histories = repo_result
        .and_then(|result| result.as_ref().ok())
        .or(cached)
        .unwrap_or(&empty);
    let candidates = CandidateCollector::new(config, installations, histories).collect();
    let pending: HashSet<_> = candidates
        .iter()
        .map(|candidate| candidate.name.as_str())
        .collect();
    let records = local.records();
    let mut related = HashMap::new();
    let mut discovered = Vec::new();
    for game in &records {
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
            *related.entry(name).or_insert(0) += 1;
        }
        discovered.push((game, proposed, matched.len(), trusted.is_some()));
    }

    let mut rows = vec![
        action(
            "scan",
            "Scan a directory…",
            "Look for games or saves in another library or Wine prefix.",
            Action::Scan,
        ),
        action(
            "manual",
            "Enter a game manually…",
            "Enter a game name and check for backup matches.",
            Action::Manual,
        ),
        action("back", "Back", "Leave this list.", Action::Back),
    ];
    if matches!(repo_result, Some(Err(_))) {
        rows.insert(
            0,
            action(
                "retry",
                "Retry repository check",
                "Ask Restic for up-to-date backup information.",
                Action::Retry,
            ),
        );
    }
    let actions = rows.len();
    for (game, proposed, match_count, trusted) in discovered {
        let mut label = format!("{} · Found locally ({})", game.name, game.platform_short);
        if let Some(name) = proposed {
            if histories.contains_key(name) {
                label.push_str(&format!(
                    " · {}: {name}",
                    if trusted {
                        "Backup history"
                    } else {
                        "Possible backup"
                    }
                ));
            } else {
                label.push_str(&format!(" · Tracked as {name}"));
            }
        } else if match_count > 1 {
            label.push_str(&format!(" · {match_count} possible backup matches"));
        }
        let mut preview = PreviewBuilder::new()
            .header(NerdFont::Gamepad, &game.name)
            .field("Found on this device", &game.platform);
        if let Some(path) = &game.save_path {
            preview = preview.field("Local saves", path);
        }
        if let Some(path) = &game.game_path {
            preview = preview.field("Local game", path);
        }
        if let Some(name) = proposed {
            if let Some(history) = histories.get(name) {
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
            }
        } else if match_count > 1 {
            preview = preview.blank().field(
                "Possible backups",
                &format!("{match_count} similar backup histories; select to compare them"),
            );
        }
        rows.push(Row {
            id: format!("local:{:?}", game.unique_key),
            label,
            preview: preview.text("Select to review the setup choices.").build(),
            action: Action::Local(game.unique_key.clone()),
        });
    }
    for candidate in candidates {
        if related.get(candidate.name.as_str()) == Some(&1) {
            continue;
        }
        rows.push(Row {
            id: format!("history:{:?}", candidate.name),
            label: candidate.summary_line(),
            preview: candidate.preview(),
            action: Action::Existing(candidate.name),
        });
    }
    rows[actions..].sort_by_cached_key(|row| row.label.to_lowercase());
    let mut status = match repo_result {
        Some(Ok(_)) => "Repository checked.".to_owned(),
        Some(Err(_)) if cached.is_some() => {
            "Could not check the repository · showing cached backups.".into()
        }
        Some(Err(_)) => "Could not check the repository · backup status unknown.".into(),
        None if cached.is_some() => "Checking repository · showing cached backups.".into(),
        None => "Checking repository for backups…".into(),
    };
    if !discovery_finished {
        status.push_str(if scanning_directory {
            "  Scanning directory…"
        } else {
            "  Looking for local games…"
        });
    } else if local.error.get().is_some() {
        status.push_str("  Local discovery could not finish.");
    }
    ChoiceFrame {
        rows: rows
            .into_iter()
            .map(|row| ChoiceRow::new(row.id.clone(), row))
            .collect(),
        status: Some(status),
    }
}
