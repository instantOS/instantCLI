//! Wiring for one interactive setup session: the browse loop, per-action
//! handlers, and the launch-only resolution entry point.

use std::collections::BTreeSet;

use anyhow::{Context, Result};

use crate::game::config::{InstallationsConfig, InstantGameConfig};
use crate::game::games::{AddGameOptions, GameManager, prompt_scan_directory};
use crate::game::setup::catalog::RepositoryLookup;
use crate::game::setup::{CandidateCategory, CandidateCollector, handle_candidate};
use crate::menu_utils::{DialogOutcome, FzfWrapper, MenuCursor, choose_sort};

use super::actions::{CheckBackups, check_before_adding, configure_launch_only, setup_existing};
use super::model::{Action, LocalScan};
use super::sort::SetupSort;
use super::view::{
    BrowseOptions, HistoryChoice, LocalChoice, browse, choose_history, choose_local, separate_name,
};

pub(crate) fn run(options: AddGameOptions) -> Result<()> {
    Session::new(options)?.run()
}

enum Flow {
    Continue,
    Done,
}

struct Session {
    config: InstantGameConfig,
    installations: InstallationsConfig,
    repo: RepositoryLookup,
    local: LocalScan,
    scan: Option<(String, LocalScan)>,
    hide_existing: bool,
    sort: SetupSort,
    cursor: MenuCursor,
    options: AddGameOptions,
}

impl Session {
    fn new(options: AddGameOptions) -> Result<Self> {
        let config = InstantGameConfig::load()?;
        let installations = InstallationsConfig::load()?;
        let repo = RepositoryLookup::start(&config)?;
        let local = LocalScan::start(None, !options.no_cache)?;
        Ok(Self {
            config,
            installations,
            repo,
            local,
            scan: None,
            hide_existing: false,
            sort: SetupSort::default(),
            cursor: MenuCursor::new(),
            options,
        })
    }

    fn run(&mut self) -> Result<()> {
        loop {
            // Escape in a scanned view returns to the general list, matching
            // the Back row; only leaving the general list ends the session.
            let action = self.browse()?.unwrap_or(Action::Back);
            let done = match action {
                Action::Back => {
                    if self.scan.take().is_none() {
                        return Ok(());
                    }
                    false
                }
                Action::Scan => {
                    self.scan_directory()?;
                    false
                }
                Action::Retry => {
                    self.repo = RepositoryLookup::start(&self.config)?;
                    false
                }
                Action::ToggleHidden => {
                    self.hide_existing = !self.hide_existing;
                    false
                }
                Action::Sort => {
                    if let Some(chosen) = choose_sort(self.sort)? {
                        self.sort = chosen;
                    }
                    false
                }
                Action::Manual => matches!(self.handle_manual()?, Flow::Done),
                Action::Local(key) => matches!(self.handle_local(&key)?, Flow::Done),
                Action::Existing(name) => matches!(self.handle_existing(&name)?, Flow::Done),
                Action::Heading => false,
            };
            if done {
                return Ok(());
            }
        }
    }

    fn active_local(&self) -> &LocalScan {
        self.scan
            .as_ref()
            .map(|(_, scan)| scan)
            .unwrap_or(&self.local)
    }

    fn browse(&mut self) -> Result<Option<Action>> {
        let path = self.scan.as_ref().map(|(path, _)| path.as_str());
        let local = match &self.scan {
            Some((_, scan)) => scan,
            None => &self.local,
        };
        browse(
            &self.config,
            &self.installations,
            local,
            &self.repo,
            BrowseOptions {
                path,
                hide_existing: self.hide_existing,
                sort: self.sort,
            },
            &mut self.cursor,
        )
    }

    fn scan_directory(&mut self) -> Result<()> {
        let Some(path) = prompt_scan_directory()? else {
            return Ok(());
        };
        let local = LocalScan::start(Some(path.clone()), !self.options.no_cache)?;
        self.scan = Some((path, local));
        Ok(())
    }

    fn handle_manual(&mut self) -> Result<Flow> {
        let DialogOutcome::Submitted(name) = FzfWrapper::input("Enter game name")? else {
            return Ok(Flow::Continue);
        };
        let name = name.trim();
        if name.is_empty() {
            FzfWrapper::message("Game name cannot be empty.")?;
            return Ok(Flow::Continue);
        }

        match check_before_adding(&self.repo)? {
            CheckBackups::Ready(histories) => {
                match choose_history(name, None, &self.installations, &self.repo.key, histories)? {
                    HistoryChoice::Use(target) => setup_existing(
                        &target,
                        histories.get(&target),
                        None,
                        Some((name, &self.options)),
                        &self.repo.key,
                    )?,
                    HistoryChoice::New => {
                        let Some(new_name) = separate_name(name, histories)? else {
                            return Ok(Flow::Continue);
                        };
                        if self.config.games.iter().any(|game| game.name.0 == new_name) {
                            setup_existing(
                                &new_name,
                                None,
                                None,
                                Some((name, &self.options)),
                                &self.repo.key,
                            )?;
                        } else {
                            let mut manual = self.options.clone();
                            manual.name = Some(new_name);
                            let Some(details) = GameManager::prompt_manual_details(manual)? else {
                                return Ok(Flow::Continue);
                            };
                            GameManager::save_manual_details(details)?;
                        }
                    }
                    HistoryChoice::Browse | HistoryChoice::Back => return Ok(Flow::Continue),
                }
                Ok(Flow::Done)
            }
            CheckBackups::LaunchOnly(error) => {
                if configure_launch_only(
                    name,
                    None,
                    self.options.launch_command.as_deref(),
                    &self.repo.key,
                    error,
                )? {
                    Ok(Flow::Done)
                } else {
                    Ok(Flow::Continue)
                }
            }
            CheckBackups::Back => Ok(Flow::Continue),
        }
    }

    fn handle_local(&mut self, key: &str) -> Result<Flow> {
        let mut game = self
            .active_local()
            .records()
            .into_iter()
            .find(|game| game.unique_key == key)
            .context("The discovered game is no longer available")?;
        if !super::view::confirm_save_match(&game)? {
            return Ok(Flow::Continue);
        }
        let histories = match check_before_adding(&self.repo)? {
            CheckBackups::Ready(histories) => histories,
            CheckBackups::LaunchOnly(error) => {
                return if configure_launch_only(
                    &game.name,
                    Some(&game),
                    None,
                    &self.repo.key,
                    error,
                )? {
                    Ok(Flow::Done)
                } else {
                    Ok(Flow::Continue)
                };
            }
            CheckBackups::Back => return Ok(Flow::Continue),
        };

        match choose_history(
            &game.name,
            Some(&game),
            &self.installations,
            &self.repo.key,
            histories,
        )? {
            HistoryChoice::Use(name) => setup_existing(
                &name,
                histories.get(&name),
                Some(&game),
                None,
                &self.repo.key,
            )?,
            HistoryChoice::New => {
                if let Some(name) = game
                    .tracked_name
                    .as_deref()
                    .filter(|name| !histories.contains_key(*name))
                {
                    setup_existing(name, None, Some(&game), None, &self.repo.key)?;
                } else {
                    let Some(new_name) = separate_name(&game.name, histories)? else {
                        return Ok(Flow::Continue);
                    };
                    game.name = new_name;
                    let reserved: BTreeSet<_> = histories.keys().cloned().collect();
                    GameManager::add_discovered(game, reserved, self.options.no_cache)?;
                }
            }
            HistoryChoice::Browse | HistoryChoice::Back => return Ok(Flow::Continue),
        }
        Ok(Flow::Done)
    }

    fn handle_existing(&mut self, name: &str) -> Result<Flow> {
        let histories = match self.repo.wait()? {
            Ok(histories) => histories,
            Err(error) => {
                FzfWrapper::message(&format!("Could not verify this backup: {error}"))?;
                return Ok(Flow::Continue);
            }
        };

        if self
            .installations
            .unchecked_launches
            .iter()
            .any(|entry| entry == name)
        {
            let target =
                match choose_history(name, None, &self.installations, &self.repo.key, histories)? {
                    HistoryChoice::Use(history) => history,
                    HistoryChoice::New => {
                        let Some(new_name) = separate_name(name, histories)? else {
                            return Ok(Flow::Continue);
                        };
                        new_name
                    }
                    HistoryChoice::Browse | HistoryChoice::Back => return Ok(Flow::Continue),
                };
            setup_existing(
                &target,
                histories.get(&target),
                None,
                Some((name, &self.options)),
                &self.repo.key,
            )?;
            return Ok(Flow::Done);
        }

        let candidate = CandidateCollector::new(&self.config, &self.installations, histories)
            .collect()
            .into_iter()
            .find(|candidate| candidate.name == name);
        let Some(candidate) = candidate else {
            if !self.config.games.iter().any(|game| game.name.0 == name) {
                FzfWrapper::message("This backup is no longer listed in the repository.")?;
                return Ok(Flow::Continue);
            }
            // A linked game can temporarily have no pending candidate.
            crate::game::menu::game_menu(Some(name.into()))?;
            return Ok(Flow::Done);
        };
        if matches!(candidate.category, CandidateCategory::MissingDependencies) {
            handle_candidate(&candidate, &mut self.config, &mut self.installations)?;
            return Ok(Flow::Done);
        }

        let choice = match histories.get(name) {
            Some(history) => choose_local(
                name,
                history,
                self.active_local(),
                &self.installations,
                &self.repo.key,
            )?,
            None => LocalChoice::Manual,
        };
        match choice {
            LocalChoice::Use(record) => setup_existing(
                name,
                histories.get(name),
                Some(&record),
                None,
                &self.repo.key,
            )?,
            LocalChoice::Manual => {
                setup_existing(name, histories.get(name), None, None, &self.repo.key)?
            }
            LocalChoice::Browse | LocalChoice::Back => {
                return Ok(Flow::Continue);
            }
        }
        Ok(Flow::Done)
    }
}

/// Finish a launch-only setup from the game's own action menu. The launcher is
/// already stored; this resolves the backup history without making the user
/// find the game in the full menu again.
pub(crate) fn resolve_launch_only(name: &str) -> Result<()> {
    let config = InstantGameConfig::load()?;
    let installations = InstallationsConfig::load()?;
    let repo = RepositoryLookup::start(&config)?;
    let local = LocalScan::start(None, false)?;
    let histories = match repo.wait()? {
        Ok(histories) => histories.clone(),
        Err(error) => {
            FzfWrapper::message(&format!(
                "Could not check the repository. The launcher is still configured.\n\n{error}"
            ))?;
            return Ok(());
        }
    };

    // A launch-only setup usually comes from a local game. Give discovery a
    // moment so its Steam ID or title can confirm the history automatically.
    let _ = local
        .changed
        .recv_timeout(std::time::Duration::from_millis(500));
    let records = local.records();
    let local_record = records
        .iter()
        .find(|record| record.tracked_name.as_deref() == Some(name))
        .or_else(|| records.iter().find(|record| record.name == name))
        .cloned();
    let target = match choose_history(
        name,
        local_record.as_ref(),
        &installations,
        &repo.key,
        &histories,
    )? {
        HistoryChoice::Use(target) => target,
        HistoryChoice::New => {
            let Some(new_name) = separate_name(name, &histories)? else {
                return Ok(());
            };
            new_name
        }
        HistoryChoice::Browse | HistoryChoice::Back => return Ok(()),
    };

    let mut local_choice = LocalChoice::Manual;
    if let Some(history) = histories.get(&target) {
        // Give local discovery a moment, but never block on a slow scan.
        let _ = local
            .finished
            .recv_timeout(std::time::Duration::from_millis(400));
        local_choice = choose_local(&target, history, &local, &installations, &repo.key)?;
    }
    let options = AddGameOptions::default();
    match local_choice {
        LocalChoice::Use(record) => setup_existing(
            &target,
            histories.get(&target),
            Some(&record),
            Some((name, &options)),
            &repo.key,
        ),
        LocalChoice::Manual => setup_existing(
            &target,
            histories.get(&target),
            None,
            Some((name, &options)),
            &repo.key,
        ),
        LocalChoice::Browse | LocalChoice::Back => Ok(()),
    }
}
