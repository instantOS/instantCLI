//! The live Set Up Games menu and the follow-up history/local choosers.

use std::collections::HashMap;

use anyhow::Result;
use crossbeam_channel::{bounded, never, select_biased};

use crate::game::config::{InstallationsConfig, InstantGameConfig};
use crate::game::games::discover::DiscoveredGameRecord;
use crate::game::setup::catalog::{
    Evidence, Histories, RepositoryLookup, evidence, steam_id, title_words,
};
use crate::game::setup::restic::{SnapshotOverview, format_snapshot_timestamp};
use crate::menu_utils::{
    DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder, MenuKey, MenuKeybind,
};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::{FzfPreview, PreviewBuilder};

use super::model::{Action, FrameInput, LocalScan, frame, linked_name, matches, trusted_match};

pub(super) fn browse(
    config: &InstantGameConfig,
    installations: &InstallationsConfig,
    local: &LocalScan,
    repo: &RepositoryLookup,
    path: Option<&str>,
    hide_existing: bool,
) -> Result<Option<Action>> {
    let scanning_directory = path.is_some();
    let cached = repo.cached.clone();
    let result = repo.result.clone();
    let repo_key = repo.key.clone();
    let builder = FzfWrapper::builder()
        .header(
            HeaderBuilder::new(NerdFont::Gamepad, "Set Up Games")
                .subtitle(
                    path.unwrap_or("Games found on this device and in your backup repository"),
                )
                .field(
                    "Tracked local games",
                    if hide_existing { "hidden" } else { "shown" },
                )
                .build(),
        )
        .prompt("Find a game")
        .responsive_layout();
    let initial = frame(FrameInput {
        config,
        installations,
        local,
        repo_result: result.get(),
        cached: cached.as_ref(),
        repo_key: &repo_key,
        scanning_directory,
        hide_existing,
        discovery_finished: false,
    });
    let mut previous: HashMap<_, _> = initial
        .rows
        .iter()
        .map(|row| (row.id().to_owned(), row.clone()))
        .collect();
    let mut last_published = Some(initial.clone());
    let (choice, updates) = builder.live_items(initial)?;
    let choice = choice.keybinds(&[MenuKeybind::new(
        MenuKey::new("alt-h")?,
        if hide_existing {
            "show tracked"
        } else {
            "hide tracked"
        },
        Action::ToggleHidden,
    )]);
    let (close, dismissed) = bounded::<()>(0);
    std::thread::scope(|scope| {
        let config = config.clone();
        let installations = installations.clone();
        scope.spawn(move || {
            let mut repo_ready = repo.ready.clone();
            let mut discovery_finished = false;
            let mut local_finished = local.finished.clone();
            let mut local_changed = local.changed.clone();
            let mut last_emit = std::time::Instant::now();
            loop {
                select_biased! {
                    recv(dismissed) -> _ => break,
                    recv(repo_ready) -> _ => repo_ready = never(),
                    recv(local_finished) -> _ => {
                        discovery_finished = true;
                        local_finished = never();
                    },
                    recv(local_changed) -> changed => {
                        if changed.is_err() {
                            local_changed = never();
                            continue;
                        }
                        // Coalesce a burst of local discovery without delaying a
                        // producer that has already finished.
                        if !matches!(
                            dismissed.recv_timeout(std::time::Duration::from_millis(45)),
                            Err(crossbeam_channel::RecvTimeoutError::Timeout)
                        ) { break; }
                        let _ = local.changed.try_recv();
                    },
                }
                let mut next = frame(FrameInput {
                    config: &config,
                    installations: &installations,
                    local,
                    repo_result: result.get(),
                    cached: cached.as_ref(),
                    repo_key: &repo_key,
                    scanning_directory,
                    hide_existing,
                    discovery_finished,
                });
                // Preserve the row version when neither its presentation nor
                // action changed, so the renderer needn't retain another copy.
                for row in &mut next.rows {
                    if let Some(old) = previous.get(row.id())
                        && old.item() == row.item()
                    {
                        *row = old.clone();
                    }
                }
                previous = next
                    .rows
                    .iter()
                    .map(|row| (row.id().to_owned(), row.clone()))
                    .collect();
                if last_published.as_ref().is_some_and(|last| {
                    last.status == next.status
                        && last.rows.len() == next.rows.len()
                        && last
                            .rows
                            .iter()
                            .zip(&next.rows)
                            .all(|(old, new)| old.id() == new.id() && old.item() == new.item())
                }) {
                    continue;
                }
                // fzf ignores Enter while a tracked reload is in flight.
                // Bound how often updates can open that window during a scan.
                let delay =
                    std::time::Duration::from_millis(90).saturating_sub(last_emit.elapsed());
                if !delay.is_zero()
                    && !matches!(
                        dismissed.recv_timeout(delay),
                        Err(crossbeam_channel::RecvTimeoutError::Timeout)
                    )
                {
                    break;
                }
                last_published = Some(next.clone());
                last_emit = std::time::Instant::now();
                if updates.replace(next).is_err() {
                    break;
                }
            }
        });
        let selection = choice.select();
        drop(close);
        Ok(match selection? {
            DialogOutcome::Submitted(selection) => selection
                .action
                .or_else(|| selection.items.into_iter().next().map(|row| row.action)),
            DialogOutcome::Cancelled => None,
        })
    })
}

#[derive(Clone)]
pub(super) enum HistoryChoice {
    Use(String),
    New,
    Browse,
    Back,
}

#[derive(Clone)]
struct HistoryRow {
    label: String,
    preview: FzfPreview,
    choice: HistoryChoice,
}

impl FzfSelectable for HistoryRow {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

fn history_row(name: &str, history: &SnapshotOverview, reason: Option<Evidence>) -> HistoryRow {
    let mut preview = PreviewBuilder::new()
        .header(NerdFont::BackupRestore, name)
        .field("Snapshots", &history.snapshot_count.to_string());
    if let Some(time) = history
        .latest_snapshot_time
        .as_deref()
        .and_then(|time| format_snapshot_timestamp(time, history.latest_snapshot_host.as_deref()))
    {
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
    if !history.steam_ids.is_empty() {
        preview = preview.field(
            "Steam app IDs",
            &history
                .steam_ids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    for path in history.unique_paths.iter().take(3) {
        preview = preview.bullet(&path.summary());
    }
    let reason = match reason {
        Some(Evidence::Steam) => "Same Steam app ID",
        Some(Evidence::Title) => "Similar title",
        Some(Evidence::Linked) => "Previously linked",
        None => "Existing backup history",
    };
    HistoryRow {
        label: format!("{name} · {reason}"),
        preview: preview.blank().text("Linking uses this exact backup history. No saves are moved until you choose what to do with them.").build(),
        choice: HistoryChoice::Use(name.into()),
    }
}

pub(super) fn choose_history(
    name: &str,
    local: Option<&DiscoveredGameRecord>,
    installations: &InstallationsConfig,
    repo_key: &str,
    histories: &Histories,
) -> Result<HistoryChoice> {
    let matched = matches(name, local, installations, repo_key, histories);
    if let Some(name) = trusted_match(&matched) {
        return Ok(HistoryChoice::Use(name.into()));
    }
    if histories.is_empty() {
        return Ok(HistoryChoice::New);
    }
    let mut all = false;
    loop {
        // Back is the default even when one or more histories are suggested.
        let mut rows = vec![HistoryRow {
            label: "Back".into(),
            preview: FzfPreview::Text("Return without changing the game or its saves.".into()),
            choice: HistoryChoice::Back,
        }];
        if all {
            let mut names: Vec<_> = histories.keys().collect();
            names.sort_by_cached_key(|name| (name.to_lowercase(), name.as_str()));
            rows.extend(
                names
                    .into_iter()
                    .map(|name| history_row(name, &histories[name], None)),
            );
        } else {
            rows.extend(
                matched
                    .iter()
                    .map(|(name, history, reason)| history_row(name, history, Some(*reason))),
            );
        }
        rows.push(HistoryRow {
            label: if histories.contains_key(name) {
                "Set up separately under a different name…".into()
            } else {
                "Set up as a separate game".into()
            },
            preview: FzfPreview::Text(
                "Keep all existing histories separate and set up this game under its own name."
                    .into(),
            ),
            choice: HistoryChoice::New,
        });
        if !all {
            rows.push(HistoryRow {
                label: "Browse all backup histories…".into(),
                preview: FzfPreview::Text(
                    "Use this if the game was backed up under a different name.".into(),
                ),
                choice: HistoryChoice::Browse,
            });
        }
        let subtitle = if all {
            "Choose the exact backup history to use."
        } else if matched.is_empty() {
            "No likely match. You can still look for a backup under another name."
        } else {
            "These could be the same game. Choose a history only if you recognize it."
        };
        match FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(
                HeaderBuilder::new(NerdFont::BackupRestore, format!("Backups for {name}"))
                    .subtitle(subtitle)
                    .build(),
            )
            .responsive_layout()
            .items(rows)
            .select_one()?
        {
            DialogOutcome::Submitted(HistoryRow {
                choice: HistoryChoice::Browse,
                ..
            }) => all = true,
            DialogOutcome::Submitted(row) => return Ok(row.choice),
            DialogOutcome::Cancelled => return Ok(HistoryChoice::Back),
        }
    }
}

pub(super) fn separate_name(name: &str, histories: &Histories) -> Result<Option<String>> {
    if !histories.contains_key(name) {
        return Ok(Some(name.into()));
    }
    loop {
        let DialogOutcome::Submitted(name) = FzfWrapper::input("Name for the separate game")?
        else {
            return Ok(None);
        };
        let name = name.trim();
        if !name.is_empty() && !histories.contains_key(name) {
            return Ok(Some(name.into()));
        }
        FzfWrapper::message("Enter a nonempty name that is not already used by a backup history.")?;
    }
}

#[derive(Clone)]
pub(super) enum LocalChoice {
    Use(Box<DiscoveredGameRecord>),
    Browse,
    Wait,
    Manual,
    Back,
}

#[derive(Clone)]
struct LocalRow {
    label: String,
    preview: FzfPreview,
    choice: LocalChoice,
}

impl FzfSelectable for LocalRow {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

pub(super) fn choose_local(
    name: &str,
    history: &SnapshotOverview,
    local: &LocalScan,
    installations: &InstallationsConfig,
    repo_key: &str,
) -> Result<LocalChoice> {
    let mut browse_all = false;
    let history_words = title_words(name);
    loop {
        let found = local.records();
        let mut matches: Vec<_> = found
            .iter()
            .filter_map(|record| {
                let matched = evidence(
                    &title_words(&record.name),
                    steam_id(record),
                    linked_name(record, installations, repo_key),
                    name,
                    &history_words,
                    history,
                );
                (browse_all || matched.is_some()).then_some((record, matched))
            })
            .collect();
        matches.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
        if let [(record, Some(Evidence::Linked | Evidence::Steam))] = &matches[..] {
            return Ok(LocalChoice::Use(Box::new((*record).clone())));
        }
        let mut rows: Vec<_> = matches
            .into_iter()
            .map(|(record, _)| {
                let mut preview = PreviewBuilder::new()
                    .header(NerdFont::Gamepad, &record.name)
                    .field("Platform", &record.platform);
                if let Some(path) = &record.save_path {
                    preview = preview.field("Detected saves", path);
                }
                if let Some(path) = &record.game_path {
                    preview = preview.field("Local game", path);
                }
                LocalRow {
                    label: format!("Use {} ({})", record.name, record.platform_short),
                    preview: preview
                        .text("Use this installation with the selected backup history.")
                        .build(),
                    choice: LocalChoice::Use(Box::new(record.clone())),
                }
            })
            .collect();
        if !matches!(
            local.finished.try_recv(),
            Err(crossbeam_channel::TryRecvError::Disconnected)
        ) {
            rows.push(LocalRow {
                label: "Wait for local discovery…".into(),
                preview: FzfPreview::Text(
                    "Look for local launch commands and save paths before continuing.".into(),
                ),
                choice: LocalChoice::Wait,
            });
        }
        if !browse_all && !found.is_empty() {
            rows.push(LocalRow {
                label: "Browse all games found locally…".into(),
                preview: FzfPreview::Text(
                    "Find the local installation if it uses an unrelated title.".into(),
                ),
                choice: LocalChoice::Browse,
            });
        }
        rows.extend([
            LocalRow {
                label: "Enter local details manually".into(),
                preview: FzfPreview::None,
                choice: LocalChoice::Manual,
            },
            LocalRow {
                label: "Back".into(),
                preview: FzfPreview::None,
                choice: LocalChoice::Back,
            },
        ]);
        match FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(
                HeaderBuilder::new(NerdFont::Desktop, format!("Set up {name} on this device"))
                    .build(),
            )
            .responsive_layout()
            .items(rows)
            .select_one()?
        {
            DialogOutcome::Submitted(LocalRow {
                choice: LocalChoice::Wait,
                ..
            }) => {
                println!("Looking for local games…");
                let _ = local.finished.recv();
            }
            DialogOutcome::Submitted(LocalRow {
                choice: LocalChoice::Browse,
                ..
            }) => browse_all = true,
            DialogOutcome::Submitted(row) => return Ok(row.choice),
            DialogOutcome::Cancelled => return Ok(LocalChoice::Back),
        }
    }
}
