//! Mutations performed after a setup choice: register the device, reuse a
//! history, configure a launcher, or defer saves explicitly.

use anyhow::Result;

use crate::game::config::{
    DiscoveryLink, Game, GameInstallation, InstallationsConfig, InstantGameConfig,
};
use crate::game::games::AddGameOptions;
use crate::game::games::discover::DiscoveredGameRecord;
use crate::game::launch_command::LaunchCommand;
use crate::game::platforms::{LaunchCommandBuilderContext, build_optional_launch_command};
use crate::game::setup::CandidateCollector;
use crate::game::setup::catalog::{Histories, RepositoryLookup, discovery_key, title_words};
use crate::game::setup::restic::SnapshotOverview;
use crate::menu_utils::{ConfirmResult, DialogOutcome, FzfWrapper, HeaderBuilder};
use crate::ui::nerd_font::NerdFont;

fn register_device(
    config: &mut InstantGameConfig,
    installations: &mut InstallationsConfig,
    name: &str,
    launch: Option<LaunchCommand>,
    local: Option<&DiscoveredGameRecord>,
    repo_key: &str,
    unchecked_name: Option<&str>,
) -> Result<()> {
    let new_game = !config.games.iter().any(|game| game.name.0 == name);
    if new_game {
        config.games.push(Game::new(name));
    }
    if let Some(previous) = unchecked_name.filter(|previous| *previous != name)
        && installations
            .unchecked_launches
            .iter()
            .any(|entry| entry == previous)
        && !config.games.iter().any(|game| {
            game.name.0 == previous && (game.save_group.is_some() || !game.dependencies.is_empty())
        })
        && installations.installations.iter().any(|entry| {
            entry.game_name.0 == previous && entry.saves.is_none() && entry.dependencies.is_empty()
        })
    {
        config.games.retain(|game| game.name.0 != previous);
        installations
            .installations
            .retain(|entry| entry.game_name.0 != previous);
        installations
            .unchecked_launches
            .retain(|entry| entry != previous);
    }
    if let Some(launch) = launch {
        if let Some(entry) = installations
            .installations
            .iter_mut()
            .find(|entry| entry.game_name.0 == name)
        {
            if entry.launch_command.is_none() {
                entry.launch_command = Some(launch);
            }
        } else {
            installations.installations.push(GameInstallation {
                game_name: name.into(),
                saves: None,
                launch_command: Some(launch),
                dependencies: Vec::new(),
            });
        }
    }
    let link_key = local.map(discovery_key).or_else(|| {
        unchecked_name
            .filter(|entered| *entered != name)
            .map(|entered| format!("manual:{}", title_words(entered).join(" ")))
    });
    if let Some(key) = link_key {
        installations
            .discovery_links
            .retain(|link| link.repository != repo_key || link.discovery_key != key);
        installations.discovery_links.push(DiscoveryLink {
            repository: repo_key.into(),
            discovery_key: key,
            game_name: name.into(),
        });
    }
    if unchecked_name.is_some() {
        installations
            .unchecked_launches
            .retain(|entry| entry != name);
    } else if new_game {
        installations.unchecked_launches.push(name.into());
    }
    crate::game::config::save_pair(config, installations)
}

fn device_command(
    local: Option<&DiscoveredGameRecord>,
    path: Option<&str>,
) -> Result<DialogOutcome<Option<LaunchCommand>>> {
    let hint = local.and_then(|local| local.launch_hint.as_ref());
    if let Some(command) = hint
        .map(|hint| hint.prefilled_command())
        .transpose()?
        .flatten()
    {
        return Ok(DialogOutcome::Submitted(Some(command)));
    }
    let path = path.map(crate::common::TildePath::from_str);
    let mut builder =
        LaunchCommandBuilderContext::from_game(path.as_ref().map(|path| path.as_path()), None);
    builder.add_discovery_hint(hint);
    build_optional_launch_command(Some(&builder))
}

pub(super) fn setup_existing(
    name: &str,
    history: Option<&SnapshotOverview>,
    local: Option<&DiscoveredGameRecord>,
    manual: Option<(&str, &AddGameOptions)>,
    repo_key: &str,
) -> Result<()> {
    let mut config = InstantGameConfig::load()?;
    let mut installations = InstallationsConfig::load()?;
    let path = local
        .and_then(|local| local.save_path.as_deref())
        .or_else(|| manual.and_then(|(_, options)| options.save_path.as_deref()));
    let local_launch_configured = installations
        .installations
        .iter()
        .find(|entry| entry.game_name.0 == name)
        .is_some_and(|entry| entry.launch_command.is_some());
    let portable_launch_configured = config
        .games
        .iter()
        .find(|game| game.name.0 == name)
        .is_some_and(|game| game.launch_command.is_some());
    let previous = local
        .map(|game| game.name.as_str())
        .or_else(|| manual.map(|(entered_name, _)| entered_name))
        .unwrap_or(name);
    // Resolving an earlier launch-only setup keeps the command that was
    // already configured instead of asking the user to build it again.
    let unresolved_launch = installations
        .unchecked_launches
        .iter()
        .any(|entry| entry == previous)
        .then(|| {
            installations
                .installations
                .iter()
                .find(|entry| entry.game_name.0 == previous)
                .and_then(|entry| entry.launch_command.clone())
        })
        .flatten();
    let launch = if let Some(command) =
        manual.and_then(|(_, options)| options.launch_command.as_deref())
    {
        Some(LaunchCommand::from_shell(command))
    } else if local_launch_configured || local.is_none() && portable_launch_configured {
        None
    } else if unresolved_launch.is_some() {
        unresolved_launch
    } else if local.is_none()
        && let Some(app_id) = history.and_then(|history| {
            (history.steam_ids.len() == 1).then(|| *history.steam_ids.first().unwrap())
        })
    {
        // A history written by a newer release can identify the store game
        // even when discovery finds no local install for it.
        println!(
            "{} Using Steam app {app_id} from the selected backup history as the launch command.",
            char::from(NerdFont::Info)
        );
        Some(LaunchCommand::from_shell(format!(
            "steam steam://rungameid/{app_id}"
        )))
    } else {
        match device_command(local, path)? {
            DialogOutcome::Submitted(launch) => launch,
            DialogOutcome::Cancelled => return Ok(()),
        }
    };
    register_device(
        &mut config,
        &mut installations,
        name,
        launch,
        local,
        repo_key,
        Some(previous),
    )?;

    if manual.is_some_and(|(_, options)| options.skip_save_setup) {
        return Ok(());
    }
    let owner = config.owner_id(name);
    if config.resolve_owner(&installations, &owner).is_ok() {
        if let Some(candidate) = CandidateCollector::new(&config, &installations, &Histories::new())
            .collect()
            .into_iter()
            .find(|candidate| candidate.name == name)
        {
            crate::game::setup::handle_candidate(&candidate, &mut config, &mut installations)?;
        } else {
            crate::game::menu::game_menu(Some(name.into()))?;
        }
    } else if let crate::game::ownership::OwnerId::Group(id) = owner {
        FzfWrapper::message(&format!(
            "This game uses shared saves. Bind '{id}' on this device with `ins game group bind`."
        ))?;
    } else {
        crate::game::setup::install::setup_single_game_with_discovered_path(
            name,
            &config,
            &mut installations,
            history,
            path,
        )?;
    }
    Ok(())
}

pub(super) fn configure_launch_only(
    name: &str,
    local: Option<&DiscoveredGameRecord>,
    manual_command: Option<&str>,
    repo_key: &str,
    error: Option<&str>,
) -> Result<bool> {
    if let Some(error) = error
        && FzfWrapper::builder()
        .confirm(format!("Could not check the repository.\n\n{error}\n\nYou can configure the launcher now. Saves will stay unconfigured so no separate backup history is started."))
        .yes_text("Set up launch only")
        .no_text("Back")
        .default_no()
        .confirm_dialog()? != ConfirmResult::Yes
    {
        return Ok(false);
    }
    let command = if let Some(command) = manual_command {
        Some(LaunchCommand::from_shell(command))
    } else {
        match device_command(local, local.and_then(|game| game.save_path.as_deref()))? {
            DialogOutcome::Submitted(command) => command,
            DialogOutcome::Cancelled => return Ok(false),
        }
    };
    let Some(command) = command else {
        FzfWrapper::message("No launch command was selected. Nothing was added.")?;
        return Ok(false);
    };
    // An unchecked title is not a confirmed link to a repository history.
    register_device(
        &mut InstantGameConfig::load()?,
        &mut InstallationsConfig::load()?,
        name,
        Some(command),
        None,
        repo_key,
        None,
    )?;
    FzfWrapper::message("Launcher saved. Set up saves after checking the repository.")?;
    Ok(true)
}

pub(super) enum CheckBackups<'a> {
    Ready(&'a Histories),
    LaunchOnly(Option<&'a str>),
    Back,
}

pub(super) fn check_before_adding(repo: &RepositoryLookup) -> Result<CheckBackups<'_>> {
    if repo.result.get().is_none() {
        use crate::game::setup_choice::{Choice, select};
        use crate::ui::catppuccin::colors;

        #[derive(Clone)]
        enum Action {
            Wait,
            LaunchOnly,
            Back,
        }

        let choices = vec![
            Choice {
                icon: NerdFont::Clock,
                color: colors::BLUE,
                label: "Wait for the repository check",
                description: "Look for previous backups before choosing a save path.",
                tip: "Choose this if you already play this game on another device.",
                value: Action::Wait,
            },
            Choice {
                icon: NerdFont::Play,
                color: colors::GREEN,
                label: "Set up launch only",
                description: "Configure how to start the game without waiting for storage.",
                tip: "Save sync stays off until you finish setting up saves.",
                value: Action::LaunchOnly,
            },
            Choice {
                icon: NerdFont::ArrowLeft,
                color: colors::SUBTEXT0,
                label: "Back",
                description: "Return to game selection.",
                tip: "No game will be added.",
                value: Action::Back,
            },
        ];
        let header = HeaderBuilder::new(NerdFont::BackupRestore, "Checking for existing backups");
        match select(header, choices)?.map(|choice| choice.value) {
            Some(Action::Wait) => {}
            Some(Action::LaunchOnly) => return Ok(CheckBackups::LaunchOnly(None)),
            Some(Action::Back) | None => return Ok(CheckBackups::Back),
        }
    }
    Ok(match repo.wait()? {
        Ok(histories) => CheckBackups::Ready(histories),
        Err(error) => CheckBackups::LaunchOnly(Some(error)),
    })
}
