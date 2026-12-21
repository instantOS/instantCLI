//! The live Set Up Games menu and the follow-up history/local choosers.

use anyhow::Result;
use crossbeam_channel::{never, select_biased};

use crate::game::config::{DiscoveryLink, InstallationsConfig, InstantGameConfig};
use crate::game::games::discover::DiscoveredGameRecord;
use crate::game::setup::catalog::{
    Evidence, Histories, RepositoryLookup, evidence, steam_id, title_words,
};
use crate::game::setup::restic::{SnapshotOverview, format_snapshot_timestamp};
use crate::menu_utils::{
    ChoiceFrame, ConfirmResult, DialogOutcome, FzfSelectable, FzfWrapper, GamepadButton,
    HeaderBuilder, MenuCursor, MenuKey, MenuKeybind, MenuSort, sort_keybind,
};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::{FzfPreview, PreviewBuilder};

use super::model::{
    Action, FrameInput, LocalScan, frame, linked_name, local_details, matches, platform_icon,
    trusted_match,
};
use super::sort::SetupSort;

pub(super) struct BrowseOptions<'a> {
    pub path: Option<&'a str>,
    pub hide_existing: bool,
    pub sort: SetupSort,
}

pub(super) fn browse(
    config: &InstantGameConfig,
    installations: &InstallationsConfig,
    local: &LocalScan,
    repo: &RepositoryLookup,
    options: BrowseOptions<'_>,
    cursor: &mut MenuCursor,
) -> Result<Option<Action>> {
    let BrowseOptions {
        path,
        hide_existing,
        sort,
    } = options;
    let scanning_directory = path.is_some();
    let cached = repo.cached.clone();
    let result = repo.result.clone();
    let repo_key = repo.key.clone();
    let initial = frame(FrameInput {
        config,
        installations,
        local,
        repo_result: result.get(),
        cached: cached.as_ref(),
        repo_key: &repo_key,
        scanning_directory,
        hide_existing,
        sort,
        discovery_finished: false,
    });
    let rows: Vec<_> = initial.rows.iter().map(|row| row.item().clone()).collect();
    let mut builder = FzfWrapper::builder()
        .header(
            HeaderBuilder::new(NerdFont::Gamepad, "Set Up Games")
                .subtitle(
                    path.unwrap_or("Games found on this device and in your backup repository"),
                )
                .field(
                    "Tracked local games",
                    if hide_existing { "hidden" } else { "shown" },
                )
                .field("Sort", sort.label())
                .build(),
        )
        .prompt("Find a game")
        .gamepad_navigation(true)
        .responsive_layout();
    if let Some(index) = cursor.initial_index(&rows) {
        builder = builder.initial_index(index);
    }
    let (choice, updates) = builder.live_items(initial)?;
    let choice = choice.keybinds(&[
        sort_keybind()?
            .with_gamepad(GamepadButton::West)
            .map_action(Action::Sort),
        MenuKeybind::new(
            MenuKey::new("alt-h")?,
            if hide_existing {
                "show tracked"
            } else {
                "hide tracked"
            },
            Action::ToggleHidden,
        )
        .with_gamepad(GamepadButton::North),
    ]);
    let config = config.clone();
    let installations = installations.clone();
    let selection = updates.with_producer(
        move |updates, dismissed| {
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
                let next = frame(FrameInput {
                    config: &config,
                    installations: &installations,
                    local,
                    repo_result: result.get(),
                    cached: cached.as_ref(),
                    repo_key: &repo_key,
                    scanning_directory,
                    hide_existing,
                    sort,
                    discovery_finished,
                });
                if updates.replace_if_changed(next)? {
                    last_emit = std::time::Instant::now();
                }
            }
            Ok(())
        },
        || choice.select(),
    )?;
    Ok(match selection {
        DialogOutcome::Submitted(selection) => {
            if let Some(focused) = selection.items.first() {
                cursor.update_from_key(&focused.fzf_key());
            }
            selection
                .action
                .or_else(|| selection.items.into_iter().next().map(|row| row.action))
        }
        DialogOutcome::Cancelled => None,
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
        .line(colors::MAUVE, Some(NerdFont::BackupRestore), name)
        .blank();
    if let Some(time) = history
        .latest_snapshot_time
        .as_deref()
        .and_then(|time| format_snapshot_timestamp(time, history.latest_snapshot_host.as_deref()))
    {
        preview = preview.field("Latest backup", &time);
    }
    preview = preview.field("Backups", &history.snapshot_count.to_string());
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
    let reason = match reason {
        Some(Evidence::Steam) => Some("Same Steam app ID"),
        Some(Evidence::Title) => Some("Possible match"),
        Some(Evidence::Linked) => Some("Previously linked"),
        None => None,
    };
    if let Some(reason) = reason {
        preview = preview.field("Match", reason);
    }
    preview = preview
        .blank()
        .text("Use this backup history to set up saves.");
    if !history.unique_paths.is_empty() {
        preview = preview.blank().title(colors::MAUVE, "Backed-up save paths");
        for path in history.unique_paths.iter().take(3) {
            preview = preview.bullet(&path.summary());
        }
        let remaining = history.unique_paths.len().saturating_sub(3);
        if remaining > 0 {
            preview = preview.subtext(&format!("{remaining} more"));
        }
    }
    let icon = format_icon_colored(NerdFont::BackupRestore, colors::MAUVE);
    HistoryRow {
        label: match reason {
            Some(reason) => format!("{icon} {name} · {reason}"),
            None => format!("{icon} {name}"),
        },
        preview: preview.build(),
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
            label: format!("{} Back", format_back_icon()),
            preview: PreviewBuilder::new()
                .line(colors::MAUVE, Some(NerdFont::ArrowLeft), "Back")
                .blank()
                .text("Return to the game list.")
                .build(),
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
        let mut new_preview = PreviewBuilder::new()
            .line(
                colors::MAUVE,
                Some(NerdFont::CloudUpload),
                "Set Up New Save Backups",
            )
            .blank()
            .text("Start a new backup history using this device’s saves.");
        if histories.contains_key(name) {
            new_preview = new_preview
                .blank()
                .subtext("A backup already uses this name. Choose a new name to continue.");
        }
        rows.push(HistoryRow {
            label: format!(
                "{} Set up new backups…",
                format_icon_colored(NerdFont::CloudUpload, colors::GREEN)
            ),
            preview: new_preview.build(),
            choice: HistoryChoice::New,
        });
        if !all {
            rows.push(HistoryRow {
                label: format!(
                    "{} Search all backups…",
                    format_icon_colored(NerdFont::Search, colors::BLUE)
                ),
                preview: PreviewBuilder::new()
                    .line(colors::MAUVE, Some(NerdFont::Search), "Search All Save Backups")
                    .blank()
                    .text("Look for this game’s saves, even if they were backed up under a different name.")
                    .build(),
                choice: HistoryChoice::Browse,
            });
        }
        let subtitle = if all {
            "Choose a backup for this game."
        } else if matched.is_empty() {
            "No save backup matched this game."
        } else {
            "Choose a backup you recognize."
        };
        let menu = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(
                HeaderBuilder::new(NerdFont::BackupRestore, format!("Backups for {name}"))
                    .subtitle(subtitle)
                    .build(),
            )
            .responsive_layout()
            .prompt(if all {
                "Find a save backup"
            } else {
                "Save setup"
            })
            .items(rows);
        let selection = if all { menu } else { menu.padded() }.select_one()?;
        match selection {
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

#[derive(Clone, PartialEq)]
pub(super) enum LocalChoice {
    Use(Box<DiscoveredGameRecord>),
    Browse,
    Manual,
    Back,
}

#[derive(Clone, PartialEq)]
struct LocalRow {
    label: String,
    preview: FzfPreview,
    choice: LocalChoice,
}

impl LocalRow {
    fn action(icon: NerdFont, color: &str, label: &str, detail: &str, choice: LocalChoice) -> Self {
        Self {
            label: format!("{} {label}", format_icon_colored(icon, color)),
            preview: PreviewBuilder::new()
                .header(icon, label)
                .text(detail)
                .build(),
            choice,
        }
    }
}

impl FzfSelectable for LocalRow {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_key(&self) -> String {
        match &self.choice {
            LocalChoice::Use(record) => format!("local:{:?}", record.unique_key),
            LocalChoice::Browse => "browse".into(),
            LocalChoice::Manual => "manual".into(),
            LocalChoice::Back => "back".into(),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

struct LocalPicker<'a> {
    name: &'a str,
    history: &'a SnapshotOverview,
    history_words: Vec<String>,
    local: &'a LocalScan,
    links: &'a [DiscoveryLink],
    repo_key: &'a str,
}

impl LocalPicker<'_> {
    fn matches<'a>(
        &self,
        found: &'a [DiscoveredGameRecord],
        browse_all: bool,
    ) -> Vec<(&'a DiscoveredGameRecord, Option<Evidence>)> {
        let mut matches: Vec<_> = found
            .iter()
            .filter_map(|record| {
                let matched = evidence(
                    &title_words(&record.name),
                    steam_id(record),
                    linked_name(record, self.links, self.repo_key),
                    self.name,
                    &self.history_words,
                    self.history,
                );
                (browse_all || matched.is_some()).then_some((record, matched))
            })
            .collect();
        matches.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
        matches
    }

    fn frame(&self, scanning: bool, browse_all: bool) -> ChoiceFrame<LocalRow> {
        let found = self.local.records();
        let matches = self.matches(&found, browse_all);
        let status = if scanning {
            "Looking for local games…"
        } else if self.local.error.get().is_some() {
            "Local discovery could not finish."
        } else if found.is_empty() {
            "No local games detected."
        } else if matches.is_empty() {
            "No matching installation found."
        } else if browse_all {
            "Choose the installation that belongs to this backup."
        } else {
            "Confirm which installation belongs to this backup."
        };
        let name = self.name;
        let mut rows: Vec<_> = matches
            .into_iter()
            .map(|(record, evidence)| {
                let (icon, color) = platform_icon(&record.platform_short);
                let mut preview = PreviewBuilder::new()
                    .header(icon, &record.name)
                    .field("Platform", &record.platform);
                if let Some(reason) = match evidence {
                    Some(Evidence::Linked) => Some("Previously linked"),
                    Some(Evidence::Steam) => Some("Same Steam app ID"),
                    Some(Evidence::Title) => Some("Possible match"),
                    None => None,
                } {
                    preview = preview.field("Match", reason);
                }
                let preview = local_details(preview, record);
                LocalRow {
                    label: format!(
                        "{} {} ({})",
                        format_icon_colored(icon, color),
                        record.selection_label(),
                        record.platform_short
                    ),
                    preview: preview
                        .blank()
                        .text(&format!(
                            "Use this installation's detected details to set up backups for {name}."
                        ))
                        .build(),
                    choice: LocalChoice::Use(Box::new(record.clone())),
                }
            })
            .collect();
        rows.push(LocalRow::action(
            NerdFont::Edit,
            colors::BLUE,
            "Continue with manual setup",
            "Set a launch command if needed, then choose where the saves belong on this device.",
            LocalChoice::Manual,
        ));
        if !browse_all && !found.is_empty() {
            rows.push(LocalRow::action(
                NerdFont::Search,
                colors::TEAL,
                "Search all detected games…",
                "Look here if the local installation uses a different name from the backup.",
                LocalChoice::Browse,
            ));
        }
        rows.push(LocalRow::action(
            NerdFont::ArrowLeft,
            colors::OVERLAY1,
            "Back",
            if browse_all {
                "Return to the setup options for this backup."
            } else {
                "Return to the previous menu."
            },
            LocalChoice::Back,
        ));

        ChoiceFrame::from_items(rows).with_status(status)
    }

    fn scanning(&self) -> bool {
        !matches!(
            self.local.finished.try_recv(),
            Err(crossbeam_channel::TryRecvError::Disconnected)
        )
    }

    fn select(&self, browse_all: bool) -> Result<LocalChoice> {
        let scanning = self.scanning();
        let (choice, updates) = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(
                HeaderBuilder::new(
                    NerdFont::Desktop,
                    format!("Local installation for {}", self.name),
                )
                .subtitle("Use a detected game to fill in launcher and save details.")
                .build(),
            )
            .prompt(if browse_all {
                "Find a local game"
            } else {
                "Choose how to continue"
            })
            .args([
                "--layout=reverse",
                "--gap=2",
                "--highlight-line",
                "--info=inline-right",
            ])
            .responsive_layout()
            .live_items(self.frame(scanning, browse_all))?;
        let selection = if scanning {
            updates.with_producer(
                |updates, dismissed| {
                    loop {
                        select_biased! {
                            recv(dismissed) -> _ => return Ok(()),
                            recv(self.local.finished) -> _ => break,
                            recv(self.local.changed) -> changed => {
                                if changed.is_err() {
                                    break;
                                }
                            }
                        }
                        // Batch discoveries so a burst doesn't repeatedly reload fzf.
                        select_biased! {
                            recv(dismissed) -> _ => return Ok(()),
                            recv(self.local.finished) -> _ => break,
                            default(std::time::Duration::from_millis(90)) => {}
                        }
                        let _ = self.local.changed.try_recv();
                        updates.replace_if_changed(self.frame(true, browse_all))?;
                    }
                    updates.replace_if_changed(self.frame(false, browse_all))?;
                    Ok(())
                },
                || choice.select(),
            )?
        } else {
            choice.select()?
        };
        Ok(match selection {
            DialogOutcome::Submitted(selection) => selection
                .items
                .into_iter()
                .next()
                .map_or(LocalChoice::Back, |row| row.choice),
            DialogOutcome::Cancelled => LocalChoice::Back,
        })
    }
}

pub(super) fn confirm_save_match(record: &DiscoveredGameRecord) -> Result<bool> {
    let Some(title) = &record.possible_save_title else {
        return Ok(true);
    };
    Ok(FzfWrapper::builder()
        .gamepad_navigation(true)
        .confirm(format!(
            "Use this save for {}?\n\nDetected as {title}\nPrefix: {}\nSave: {}",
            record.name,
            record.prefix_path.as_deref().unwrap_or_default(),
            record.save_path.as_deref().unwrap_or_default()
        ))
        .yes_text("Use this save")
        .no_text("Back")
        .default_no()
        .confirm_dialog()?
        == ConfirmResult::Yes)
}

pub(super) fn choose_local(
    name: &str,
    history: &SnapshotOverview,
    local: &LocalScan,
    installations: &InstallationsConfig,
    repo_key: &str,
) -> Result<LocalChoice> {
    let picker = LocalPicker {
        name,
        history,
        history_words: title_words(name),
        local,
        links: &installations.discovery_links,
        repo_key,
    };
    // Only skip the chooser before it opens. The scan can publish new
    // options while the chooser is open, but only the user can pick one.
    if !picker.scanning() && local.error.get().is_none() {
        let found = local.records();
        if found.is_empty() {
            return Ok(LocalChoice::Manual);
        }
        if let [(record, Some(Evidence::Linked | Evidence::Steam))] =
            picker.matches(&found, false).as_slice()
            && record.possible_save_title.is_none()
        {
            return Ok(LocalChoice::Use(Box::new((*record).clone())));
        }
    }
    let mut browse_all = false;
    loop {
        match picker.select(browse_all)? {
            LocalChoice::Use(ref record) if !confirm_save_match(record)? => continue,
            LocalChoice::Browse => browse_all = true,
            LocalChoice::Back if browse_all => browse_all = false,
            choice => return Ok(choice),
        }
    }
}
