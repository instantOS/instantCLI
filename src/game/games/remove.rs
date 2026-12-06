use crate::game::config::{Game, InstallationsConfig, InstantGameConfig};
use crate::game::games::selection::select_game_interactive;
use crate::menu_utils::{ConfirmResult, FzfWrapper};
use crate::ui::nerd_font::NerdFont;
use anyhow::{Context, Result};

pub(crate) enum RemovalOutcome {
    Removed,
    Cancelled,
    NotFound,
}

pub fn remove_game(game_name: Option<String>, force: bool) -> Result<()> {
    let game_name = match game_name {
        Some(name) => name,
        None => match select_game_interactive(Some("Select a game to remove:"))? {
            Some(name) => name,
            None => return Ok(()),
        },
    };

    match remove_tracked_game(&game_name, force)? {
        RemovalOutcome::Removed => println!(
            "{} Game '{game_name}' removed successfully!",
            NerdFont::Check
        ),
        RemovalOutcome::Cancelled => println!("Game removal cancelled."),
        RemovalOutcome::NotFound => eprintln!("Game '{game_name}' not found in configuration."),
    }
    Ok(())
}

pub(crate) fn remove_tracked_game(game_name: &str, force: bool) -> Result<RemovalOutcome> {
    let mut config = InstantGameConfig::load().context("Failed to load game configuration")?;
    let mut installations =
        InstallationsConfig::load().context("Failed to load installations configuration")?;
    let _lock = crate::game::save_runtime::SaveLock::owner(&config.owner_id(game_name))?;
    let Some(game_index) = config.games.iter().position(|g| g.name.0 == game_name) else {
        return Ok(RemovalOutcome::NotFound);
    };

    if !force && !confirm_removal(&config.games[game_index])? {
        return Ok(RemovalOutcome::Cancelled);
    }
    remove_game_entry(&mut config, &mut installations, game_index, game_name)?;
    Ok(RemovalOutcome::Removed)
}

fn confirm_removal(game: &Game) -> Result<bool> {
    let result = FzfWrapper::builder()
        .gamepad_navigation(true)
        .confirm(format!(
            "Remove this game from tracking?\n\n\
             Game: {}\n\
             Description: {}\n\
             Launch command: {}\n\n\
             This removes the game entry and its save-path mapping.\n\
             Installed game files, local saves, backups, and shortcuts are kept.",
            game.name.0,
            game.description.as_deref().unwrap_or("None"),
            game.launch_command
                .as_ref()
                .map(ToString::to_string)
                .as_deref()
                .unwrap_or("None")
        ))
        .yes_text("Remove from tracking")
        .no_text("Keep Game")
        .default_no()
        .confirm_dialog()
        .context("Failed to get confirmation")?;
    Ok(matches!(result, ConfirmResult::Yes))
}

fn remove_game_entry(
    config: &mut InstantGameConfig,
    installations: &mut InstallationsConfig,
    game_index: usize,
    game_name: &str,
) -> Result<()> {
    config.games.remove(game_index);

    installations
        .installations
        .retain(|inst| inst.game_name.0 != game_name);
    installations
        .unchecked_launches
        .retain(|name| name != game_name);
    installations
        .discovery_links
        .retain(|link| link.game_name != game_name);
    // A crash here may leave an uninstalled game, which remains valid and can
    // be removed again. Do not leave an orphaned shared override without saves.
    installations.save()?;
    config.save()?;

    Ok(())
}
