use super::game_menu_message;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use instantos_terminal::Launcher;

use crate::game::config::{
    GameInstallation, InstallationsConfig, InstantGameConfig, PathContentKind,
};
use crate::game::games::GameManager;
use crate::game::games::remove::{RemovalOutcome, remove_tracked_game};
use crate::game::launch_command::LaunchCommand;
use crate::game::operations::sync::sync_game_saves;
use crate::game::operations::{desktop, launch_game, steam};
use crate::game::platforms::{LaunchCommandBuilderContext, build_emulator_launch_from_save};
use crate::game::{restic, setup};
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{ConfirmResult, DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

use super::action_menu::GameAction;
use super::run_edit_menu_for_game;
use super::state::GameState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveDirectoryOpenMethod {
    Yazi,
    Terminal,
    XdgOpen,
    Back,
}

impl std::fmt::Display for SaveDirectoryOpenMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveDirectoryOpenMethod::Yazi => write!(f, "yazi"),
            SaveDirectoryOpenMethod::Terminal => write!(f, "terminal"),
            SaveDirectoryOpenMethod::XdgOpen => write!(f, "xdg-open"),
            SaveDirectoryOpenMethod::Back => write!(f, "back"),
        }
    }
}

#[derive(Clone)]
struct SaveDirectoryOpenItem {
    display: String,
    method: SaveDirectoryOpenMethod,
    preview: FzfPreview,
}

impl FzfSelectable for SaveDirectoryOpenItem {
    fn fzf_display_text(&self) -> String {
        self.display.clone()
    }

    fn fzf_key(&self) -> String {
        self.method.to_string()
    }

    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

/// Result of handling a game action
pub(super) enum ActionResult {
    Stay, // Stay in this game's action menu
    Back, // Go back to game selection
    Exit, // Exit the menu entirely
}

/// Handle a selected game action
pub(super) fn handle_action(
    action: GameAction,
    game_name: &str,
    state: &GameState,
    exit_after: bool,
) -> Result<ActionResult> {
    match action {
        GameAction::Launch => handle_launch_action(game_name, state),
        GameAction::Tool(tool) => {
            if let Err(error) = tool.run() {
                game_menu_message(&format!("{} failed.\n\n{error:#}", tool.title()))?;
            }
            Ok(ActionResult::Stay)
        }
        GameAction::Edit => {
            run_edit_menu_for_game(game_name, &state.game_config, &state.installations)?;
            Ok(if exit_after {
                ActionResult::Exit
            } else {
                ActionResult::Stay
            })
        }
        GameAction::OpenSaveDirectory => {
            handle_open_save_directory_action(game_name, state)?;
            Ok(ActionResult::Stay)
        }
        GameAction::Setup => {
            if state
                .installations
                .installations
                .iter()
                .any(|installation| {
                    installation.game_name.0 == game_name && installation.saves.is_some()
                })
            {
                setup::setup_uninstalled_games()?;
            } else {
                setup::setup_tracked_game(game_name, None)?;
            }
            Ok(if exit_after {
                ActionResult::Exit
            } else {
                ActionResult::Stay
            })
        }
        GameAction::Move => {
            GameManager::relocate_game(Some(game_name.to_string()), None)?;
            Ok(if exit_after {
                ActionResult::Exit
            } else {
                ActionResult::Stay
            })
        }
        GameAction::Sync => {
            handle_sync_action(game_name)?;
            Ok(if exit_after {
                ActionResult::Exit
            } else {
                ActionResult::Stay
            })
        }
        GameAction::Checkpoint => {
            handle_checkpoint_action(game_name)?;
            Ok(if exit_after {
                ActionResult::Exit
            } else {
                ActionResult::Stay
            })
        }
        GameAction::AddToSteam => {
            let Some(launch_cmd) = ensure_launch_command(game_name, state)? else {
                return Ok(ActionResult::Stay);
            };
            handle_steam_action(game_name, &launch_cmd)?;
            Ok(ActionResult::Stay)
        }
        GameAction::AddToDesktop => {
            let Some(launch_cmd) = ensure_launch_command(game_name, state)? else {
                return Ok(ActionResult::Stay);
            };
            handle_desktop_action(game_name, &launch_cmd)?;
            Ok(ActionResult::Stay)
        }
        GameAction::Remove => {
            match remove_tracked_game(game_name, false) {
                Ok(RemovalOutcome::Removed) => {
                    game_menu_message(&format!("Removed '{game_name}' from tracking."))?;
                }
                Ok(RemovalOutcome::NotFound) => {
                    game_menu_message(&format!("'{game_name}' is no longer tracked."))?;
                }
                Ok(RemovalOutcome::Cancelled) => return Ok(ActionResult::Stay),
                Err(error) => {
                    game_menu_message(&format!("Failed to remove '{game_name}': {error:#}"))?;
                    return Ok(ActionResult::Stay);
                }
            }
            Ok(if exit_after {
                ActionResult::Exit
            } else {
                ActionResult::Back
            })
        }
        GameAction::Back => Ok(if exit_after {
            ActionResult::Exit
        } else {
            ActionResult::Back
        }),
    }
}

fn handle_launch_action(game_name: &str, state: &GameState) -> Result<ActionResult> {
    if ensure_launch_command(game_name, state)?.is_none() {
        return Ok(ActionResult::Stay);
    }
    launch_game(Some(game_name.to_string()))?;
    Ok(if state.needs_setup {
        ActionResult::Stay
    } else {
        ActionResult::Exit
    })
}

fn ensure_launch_command(game_name: &str, state: &GameState) -> Result<Option<String>> {
    if let Some(command) = state.launch_command.as_deref() {
        return Ok(Some(command.to_string()));
    }

    let owner = state.game_config.owner_id(game_name);
    if let Ok(saves) = state.installations.owner_saves(&owner)
        && let Some(result) = build_emulator_launch_from_save(saves.save_path.as_path())?
    {
        return match result {
            DialogOutcome::Submitted(command) => {
                save_device_launch_command(game_name, state, command).map(Some)
            }
            DialogOutcome::Cancelled => Ok(None),
        };
    }

    let installation = state
        .installations
        .installations
        .iter()
        .find(|install| install.game_name.0 == game_name);
    let context = LaunchCommandBuilderContext::from_game(
        installation.and_then(|install| {
            install
                .saves
                .as_ref()
                .map(|saves| saves.save_path.as_path())
        }),
        installation
            .and_then(|install| install.launch_command.as_ref())
            .or_else(|| {
                state
                    .game_config
                    .games
                    .iter()
                    .find(|game| game.name.0 == game_name)
                    .and_then(|game| game.launch_command.as_ref())
            }),
    );

    let Some(command) = crate::game::platforms::build_launch_command_with_context(Some(&context))?
    else {
        return Ok(None);
    };

    let mut game_config = state.game_config.clone();
    let Some(game) = game_config.games.iter_mut().find(|g| g.name.0 == game_name) else {
        return Ok(None);
    };
    game.launch_command = Some(command.clone());
    game_config.save()?;
    game_menu_message(&format!(
        "{} Launch command saved.",
        char::from(NerdFont::Check)
    ))?;

    Ok(Some(command.to_string()))
}

fn save_device_launch_command(
    game_name: &str,
    state: &GameState,
    command: LaunchCommand,
) -> Result<String> {
    let owner = state.game_config.owner_id(game_name);
    let _lock = crate::game::save_runtime::SaveLock::owner(&owner)?;
    let config = InstantGameConfig::load()?;
    anyhow::ensure!(
        config.owner_id(game_name) == owner
            && config
                .games
                .iter()
                .any(|game| game.name.0 == game_name && game.launch_command.is_none()),
        "Game configuration changed while choosing a launch command. Open the game menu and retry."
    );
    let rendered = command.to_string();
    let mut local = state.installations.clone();
    if let Some(installation) = local
        .installations
        .iter_mut()
        .find(|installation| installation.game_name.0 == game_name)
    {
        installation.launch_command = Some(command);
    } else {
        local.installations.push(GameInstallation {
            game_name: game_name.into(),
            saves: None,
            launch_command: Some(command),
            dependencies: Vec::new(),
        });
    }
    config.validate_ownership(&local)?;
    local.save()?;
    Ok(rendered)
}

fn handle_steam_action(game_name: &str, launch_cmd: &str) -> Result<()> {
    if steam::is_game_in_steam(game_name).unwrap_or(false) {
        if FzfWrapper::builder()
            .gamepad_navigation(true)
            .confirm(format!(
                "'{}' is already in Steam.\n\nRemove it?",
                game_name
            ))
            .yes_text("Remove from Steam")
            .no_text("Keep it")
            .default_no()
            .confirm_dialog()?
            == ConfirmResult::Yes
            && let Some(super::steam_guard::MutationOutcome::Applied { value, restarted }) =
                super::steam_guard::run_steam_mutation(
                    "Removing the game shortcut updates Steam.",
                    || steam::remove_game_from_steam(game_name),
                )?
        {
            if value {
                let base_msg = format!("Removed '{}' from Steam.", game_name);
                let msg = if restarted {
                    format!(
                        "{}\n\nSteam was restarted with the updated library.",
                        base_msg
                    )
                } else {
                    format!("{}\n\nStart Steam to update your library.", base_msg)
                };
                game_menu_message(&msg)?;
            } else {
                game_menu_message(&format!(
                    "'{}' was not found in Steam (maybe already removed).",
                    game_name
                ))?;
            }
        }
    } else if let Some(super::steam_guard::MutationOutcome::Applied { value, restarted }) =
        super::steam_guard::run_steam_mutation("Adding the game shortcut updates Steam.", || {
            steam::add_game_to_steam(game_name, launch_cmd)
        })?
    {
        if value {
            let base_msg = format!("Added '{}' to Steam as a non-Steam game.", game_name);
            let msg = if restarted {
                format!(
                    "{}\n\nSteam was restarted with the updated library.",
                    base_msg
                )
            } else {
                format!("{}\n\nStart Steam to see it in your library.", base_msg)
            };
            game_menu_message(&msg)?;
        } else {
            game_menu_message(&format!(
                "'{}' is already in your Steam library.",
                game_name
            ))?;
        }
    }
    Ok(())
}

fn handle_desktop_action(game_name: &str, launch_cmd: &str) -> Result<()> {
    if desktop::is_game_on_desktop(game_name).unwrap_or(false) {
        if FzfWrapper::builder()
            .gamepad_navigation(true)
            .confirm(format!(
                "'{}' is already on the Desktop.\n\nRemove it?",
                game_name
            ))
            .yes_text("Remove from Desktop")
            .no_text("Keep it")
            .default_no()
            .confirm_dialog()?
            == ConfirmResult::Yes
        {
            match desktop::remove_game_from_desktop(game_name) {
                Ok(true) => game_menu_message(&format!("Removed '{}' from Desktop.", game_name))?,
                Ok(false) => game_menu_message(&format!(
                    "'{}' was not found on the Desktop (maybe already removed).",
                    game_name
                ))?,
                Err(e) => game_menu_message(&format!("Failed to remove from Desktop: {}", e))?,
            }
        }
    } else {
        match desktop::add_game_to_desktop(game_name, launch_cmd) {
            Ok((true, Some(path))) => game_menu_message(&format!(
                "Added '{}' to Desktop.\n\nLocation: {}",
                game_name,
                path.display()
            ))?,
            Ok((true, None)) => {
                game_menu_message(&format!("Added '{}' to Desktop.", game_name))?;
            }
            Ok((false, _)) => {
                game_menu_message(&format!("'{}' is already on your Desktop.", game_name))?;
            }
            Err(e) => game_menu_message(&format!("Failed to add to Desktop: {}", e))?,
        }
    }
    Ok(())
}

/// Handle sync action - synchronize this game's saves without launching it
fn handle_sync_action(game_name: &str) -> Result<()> {
    match sync_game_saves(Some(game_name.to_string()), false, &mut |_| {}) {
        Ok(report) => {
            game_menu_message(&report.dialog_summary())?;
        }
        Err(error) => {
            game_menu_message(&format!("Sync failed: {}", error))?;
        }
    }
    Ok(())
}

/// Handle checkpoint action - select and restore from a past snapshot
fn handle_checkpoint_action(game_name: &str) -> Result<()> {
    use crate::game::restic::snapshot_selection::select_snapshot_interactive;

    // Get installation for local save comparison
    let installations = InstallationsConfig::load().context("Failed to load installations")?;
    let installation = installations
        .installations
        .iter()
        .find(|i| i.game_name.0 == game_name);

    // Select a snapshot interactively
    let snapshot_id = match select_snapshot_interactive(game_name, installation)? {
        Some(id) => id,
        None => return Ok(()), // User cancelled
    };

    // Restore the selected snapshot
    restic::restore_game_saves(Some(game_name.to_string()), Some(snapshot_id), false)
}

fn handle_open_save_directory_action(game_name: &str, state: &GameState) -> Result<()> {
    if let Err(error) = run_open_save_directory_action(game_name, state) {
        game_menu_message(&format!(
            "{} Could not open the save directory.\n\n{error:#}",
            char::from(NerdFont::CrossCircle)
        ))?;
    }

    Ok(())
}

fn run_open_save_directory_action(game_name: &str, state: &GameState) -> Result<()> {
    let owner = state
        .game_config
        .resolve_owner(&state.installations, &state.game_config.owner_id(game_name))?;
    let target_dir = save_directory_target(&owner.saves);
    let target_display = target_dir.display().to_string();

    let items = vec![
        SaveDirectoryOpenItem {
            display: format!(
                "{} Open in yazi",
                format_icon_colored(NerdFont::FolderOpen, colors::SAPPHIRE)
            ),
            method: SaveDirectoryOpenMethod::Yazi,
            preview: PreviewBuilder::new()
                .header(NerdFont::FolderOpen, "Open in yazi")
                .text("Open the save directory in the yazi file manager.")
                .subtext("Runs in the current terminal when possible, otherwise in a new terminal window.")
                .blank()
                .field("Directory", &target_display)
                .build(),
        },
        SaveDirectoryOpenItem {
            display: format!(
                "{} Open terminal here",
                format_icon_colored(NerdFont::Terminal, colors::GREEN)
            ),
            method: SaveDirectoryOpenMethod::Terminal,
            preview: PreviewBuilder::new()
                .header(NerdFont::Terminal, "Open Terminal")
                .text("Open a terminal window in the save directory.")
                .blank()
                .field("Directory", &target_display)
                .build(),
        },
        SaveDirectoryOpenItem {
            display: format!(
                "{} Open with xdg-open",
                format_icon_colored(NerdFont::Folder, colors::YELLOW)
            ),
            method: SaveDirectoryOpenMethod::XdgOpen,
            preview: PreviewBuilder::new()
                .header(NerdFont::Folder, "Open with xdg-open")
                .text("Open the save directory with the desktop default application.")
                .blank()
                .field("Directory", &target_display)
                .build(),
        },
        SaveDirectoryOpenItem {
            display: format!("{} Back", format_back_icon()),
            method: SaveDirectoryOpenMethod::Back,
            preview: PreviewBuilder::new()
                .header(NerdFont::ArrowLeft, "Back")
                .text("Return to the game action menu.")
                .build(),
        },
    ];

    let selection = FzfWrapper::builder()
        .gamepad_navigation(true)
        .header(
            HeaderBuilder::new(NerdFont::FolderOpen, "Open Save Directory")
                .field("Game", game_name)
                .build(),
        )
        .prompt("Open with")
        .responsive_layout()
        .items(items)
        .padded()
        .select_one()?;

    let method = match selection {
        crate::menu_utils::DialogOutcome::Submitted(item) => item.method,
        crate::menu_utils::DialogOutcome::Cancelled => SaveDirectoryOpenMethod::Back,
    };

    open_save_directory(method, &target_dir)
}

fn open_save_directory(method: SaveDirectoryOpenMethod, path: &Path) -> Result<()> {
    if method == SaveDirectoryOpenMethod::Back {
        return Ok(());
    }
    validate_save_directory(path)?;
    match method {
        SaveDirectoryOpenMethod::Yazi => open_directory_in_yazi(path),
        SaveDirectoryOpenMethod::Terminal => open_directory_in_terminal(path),
        SaveDirectoryOpenMethod::XdgOpen => open_directory_with_xdg_open(path),
        SaveDirectoryOpenMethod::Back => unreachable!(),
    }
}

fn validate_save_directory(path: &Path) -> Result<()> {
    crate::game::removable_storage::ensure_available(path)?;
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => anyhow::bail!("Save path is not a directory: {}", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => anyhow::bail!(
            "Save directory does not exist: {}\n\nIf it is on a removable drive, mount the drive and try again.",
            path.display()
        ),
        Err(error) => {
            Err(error).with_context(|| format!("Cannot access save directory {}", path.display()))
        }
    }
}

fn save_directory_target(saves: &crate::game::config::OwnedSaves) -> PathBuf {
    let save_path = saves.save_path.as_path();
    match saves.save_path_type {
        PathContentKind::File => save_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| save_path.to_path_buf()),
        _ => save_path.to_path_buf(),
    }
}

fn resolve_yazi_path() -> Result<PathBuf> {
    crate::common::package::expose_dependency_commands(&[
        &crate::settings::deps::YAZI,
        &crate::settings::deps::YAZI_CLI,
    ])?;
    which::which("yazi").context(
        "`yazi` command was not found in PATH. Install it or ensure it is on PATH to open the save directory in yazi.",
    )
}

/// Prefer the terminal hosting the menu. Spawning a new terminal window is
/// surprising over SSH and silently fails when no graphical display exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum YaziLaunchMode {
    CurrentTerminal,
    ExternalTerminal,
    Unavailable,
}

fn yazi_launch_mode(has_terminal: bool, has_display: bool) -> YaziLaunchMode {
    if has_terminal {
        YaziLaunchMode::CurrentTerminal
    } else if has_display {
        YaziLaunchMode::ExternalTerminal
    } else {
        YaziLaunchMode::Unavailable
    }
}

fn has_interactive_terminal() -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .is_ok()
}

fn has_graphical_display() -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
}

fn open_directory_in_yazi(path: &Path) -> Result<()> {
    let yazi_path = resolve_yazi_path()?;
    match yazi_launch_mode(has_interactive_terminal(), has_graphical_display()) {
        YaziLaunchMode::CurrentTerminal => run_yazi_in_current_terminal(&yazi_path, path),
        YaziLaunchMode::ExternalTerminal => Launcher::new(yazi_path)
            .arg(path.as_os_str())
            .title("Save Directory")
            .spawn_detached()
            .map(|_| ())
            .with_context(|| {
                format!(
                    "Failed to launch a terminal running yazi for {}",
                    path.display()
                )
            }),
        YaziLaunchMode::Unavailable => anyhow::bail!(
            "No interactive terminal or graphical display is available to open yazi.\n\nRun `yazi {}` from a terminal instead.",
            path.display()
        ),
    }
}

fn run_yazi_in_current_terminal(yazi_path: &Path, path: &Path) -> Result<()> {
    let tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .context("No interactive terminal is available to run yazi")?;
    let stdin = tty
        .try_clone()
        .context("Failed to duplicate terminal input for yazi")?;
    let stdout = tty
        .try_clone()
        .context("Failed to duplicate terminal output for yazi")?;
    let stderr = tty
        .try_clone()
        .context("Failed to duplicate terminal error output for yazi")?;

    let controller = crate::menu_utils::YaziController::prepare(yazi_path, false)?;
    let mut cmd = Command::new(yazi_path);
    if let Some(controller) = &controller {
        controller.add_client_id(&mut cmd);
    }
    cmd.arg(path)
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    let _controller_reader = controller
        .as_ref()
        .and_then(|controller| controller.attach());
    let status = cmd
        .status()
        .with_context(|| format!("Failed to run yazi for {}", path.display()))?;
    anyhow::ensure!(
        status.success(),
        "yazi exited with status {status} for {}",
        path.display()
    );
    Ok(())
}

fn open_directory_in_terminal(path: &Path) -> Result<()> {
    Launcher::default()
        .working_directory(path)
        .title("Save Directory")
        .spawn_detached()
        .map(|_| ())
        .with_context(|| format!("Failed to open a terminal in {}", path.display()))
}

fn open_directory_with_xdg_open(path: &Path) -> Result<()> {
    let xdg_open = which::which("xdg-open").context(
        "`xdg-open` command was not found in PATH. Install xdg-utils or ensure it is on PATH to open the save directory with the desktop default application.",
    )?;
    Command::new(xdg_open).arg(path).spawn().with_context(|| {
        format!(
            "Failed to open save directory with xdg-open: {}",
            path.display()
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::dot::test_util::EnvGuard;
    use crate::game::config::{Game, GameInstallation, InstallationsConfig, InstantGameConfig};
    use crate::game::launch_command::{EmulatorPlatform, LaunchCommandKind};
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};

    #[test]
    #[serial_test::serial]
    fn pcsx2_launch_uses_the_selected_installations_discs_and_accepts_manual_paths() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        use crate::game::config::{OwnedSaves, SaveGroupBinding, SharedSaveGroup};
        use crate::game::launch_command::EmulatorLauncher;

        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let _home = EnvGuard::set("HOME", home);
        let _config_home = EnvGuard::set("XDG_CONFIG_HOME", home.join(".config"));
        let bin = home.join("bin");
        std::fs::create_dir(&bin)?;
        let _path = EnvGuard::set("PATH", &bin);
        let flatpak = bin.join("flatpak");
        std::fs::write(&flatpak, "#!/bin/sh\nprintf '%s\\n' net.pcsx2.PCSX2\n")?;
        std::fs::set_permissions(&flatpak, std::fs::Permissions::from_mode(0o755))?;
        let applications = home.join("Applications");
        std::fs::create_dir(&applications)?;
        std::fs::write(applications.join("pcsx2-qt.AppImage"), "")?;

        let cards = home.join("Shared Cards");
        std::fs::create_dir(&cards)?;
        let card = cards.join("Shared.ps2");
        std::fs::write(&card, "")?;
        let manual = home.join("Manual.iso");
        std::fs::write(&manual, "")?;
        for (root, rom_dir, filename) in [
            (".config/PCSX2", "native-games", "Native.iso"),
            (
                ".var/app/net.pcsx2.PCSX2/config/PCSX2",
                "flatpak-games",
                "Flatpak.iso",
            ),
        ] {
            let ini = home.join(root).join("inis");
            let rom_dir = home.join(rom_dir);
            std::fs::create_dir_all(&ini)?;
            std::fs::create_dir(&rom_dir)?;
            std::fs::write(rom_dir.join(filename), "")?;
            std::fs::write(
                ini.join("PCSX2.ini"),
                format!(
                    "[Folders]\nMemoryCards = {}\n[GameList]\nPaths = {}\n",
                    cards.display(),
                    rom_dir.display()
                ),
            )?;
        }
        let incomplete_chd = home.join("flatpak-games/Flatpak.chd");
        let mut header = [0; 124];
        header[..8].copy_from_slice(b"MComprHD");
        header[8..12].copy_from_slice(&124_u32.to_be_bytes());
        header[12..16].copy_from_slice(&5_u32.to_be_bytes());
        header[16..20].copy_from_slice(b"lzma");
        std::fs::write(incomplete_chd, header)?;

        let name = "Tracked PS2 game";
        let mut game = Game::new(name);
        game.save_group = Some("shared".into());
        InstantGameConfig {
            games: vec![game],
            save_groups: vec![SharedSaveGroup {
                id: "shared".into(),
                name: "Shared PS2 card".into(),
            }],
            ..Default::default()
        }
        .save()?;
        InstallationsConfig {
            save_groups: vec![SaveGroupBinding {
                id: "shared".into(),
                saves: OwnedSaves::new(TildePath::new(card.clone()), PathContentKind::File),
            }],
            ..Default::default()
        }
        .save()?;

        let state = GameState::load(name)?;
        {
            let _mock = MockQueue::new().select_index(1).cancel_selection().guard();
            assert!(ensure_launch_command(name, &state)?.is_none());
            assert!(InstallationsConfig::load()?.installations.is_empty());
            assert_eq!(scripted_responses_remaining(), 0);
        }
        {
            let _mock = MockQueue::new()
                .select_index(1)
                .select_index(0)
                .message_ack()
                .select_index(1)
                .confirm_yes()
                .confirm_no()
                .confirm_yes()
                .checklist_confirm(vec![])
                .guard();
            ensure_launch_command(name, &state)?.context("No command configured")?;
            assert_eq!(scripted_responses_remaining(), 0);
        }
        let local = InstallationsConfig::load()?;
        let installation = &local.installations[0];
        let command = installation
            .launch_command
            .as_ref()
            .context("No override")?;
        let parsed = command.parsed();
        assert!(matches!(
            &parsed.kind,
            LaunchCommandKind::Emulator(emulator)
                if matches!(emulator.launcher, EmulatorLauncher::Flatpak { .. })
                    && emulator.game == home.join("flatpak-games/Flatpak.iso")
        ));
        assert!(installation.saves.is_none());
        assert_eq!(local.save_groups[0].saves.save_path.as_path(), card);

        let _mock = MockQueue::new()
            .select_index(0)
            .select_index(2)
            .input_string(manual.to_string_lossy())
            .confirm_yes()
            .confirm_no()
            .confirm_yes()
            .checklist_confirm(vec![])
            .guard();
        let outcome = build_emulator_launch_from_save(&card)?;
        assert!(matches!(
            outcome,
            Some(DialogOutcome::Submitted(command)) if matches!(
                &command.parsed().kind, LaunchCommandKind::Emulator(emulator) if emulator.game == manual
            )
        ));
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn switch_save_launch_confirms_matches_and_saves_the_chosen_rom_on_this_device() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let _home = EnvGuard::set("HOME", home);
        let _config_home = EnvGuard::set("XDG_CONFIG_HOME", home.join(".config"));
        let launcher = home.join("Applications/Eden.AppImage");
        std::fs::create_dir_all(launcher.parent().context("No launcher directory")?)?;
        std::fs::write(&launcher, "")?;
        let save_dir =
            home.join(".local/share/eden/nand/user/save/0000000000000000/profile/0100000000001abc");
        std::fs::create_dir_all(&save_dir)?;
        let rom_dir = home.join("Switch Games");
        std::fs::create_dir_all(&rom_dir)?;
        let first = rom_dir.join("First [0100000000001ABC].xci");
        let second = rom_dir.join("Second [0100000000001ABC].nsp");
        std::fs::write(&first, "")?;
        let untagged = rom_dir.join("Another title.xci");
        std::fs::write(&untagged, "")?;
        let eden_config = home.join(".config/eden");
        std::fs::create_dir_all(&eden_config)?;
        std::fs::write(
            eden_config.join("qt-config.ini"),
            format!(
                "[Paths]\nrecentFiles={}\ngamedirs\\1\\path={}\n",
                first.display(),
                rom_dir.display()
            ),
        )?;

        let name = "My renamed game";
        let fixture = game_state_with_path(name, save_dir.clone(), PathContentKind::Directory);
        fixture.game_config.save()?;
        fixture.installations.save()?;
        let state = GameState::load(name)?;
        {
            let _mock = MockQueue::new().confirm_cancelled().guard();
            assert!(ensure_launch_command(name, &state)?.is_none());
            assert!(GameState::load(name)?.launch_command.is_none());
            assert_eq!(scripted_responses_remaining(), 0);
        }
        {
            let _mock = MockQueue::new().confirm_yes().guard();
            let command = ensure_launch_command(name, &state)?.context("No command configured")?;
            assert!(command.contains("First [0100000000001ABC].xci"));
            assert_eq!(scripted_responses_remaining(), 0);
        }

        // Reset the local command and add another match. The existing picker
        // should offer both matches, even though a different ROM sorts before them.
        let mut local = InstallationsConfig::load()?;
        local.installations[0].launch_command = None;
        local.save()?;
        std::fs::write(&second, "")?;
        let state = GameState::load(name)?;
        {
            let _mock = MockQueue::new()
                .select_index(1)
                .confirm_no()
                .confirm_yes()
                .checklist_confirm(vec![])
                .guard();
            ensure_launch_command(name, &state)?.context("No command configured")?;
            assert_eq!(scripted_responses_remaining(), 0);
        }
        let mut local = InstallationsConfig::load()?;
        let installation = &local.installations[0];
        let command = installation
            .launch_command
            .as_ref()
            .context("No override")?;
        assert!(matches!(
            &command.parsed().kind,
            LaunchCommandKind::Emulator(emulator)
                if emulator.platform == EmulatorPlatform::Eden && emulator.game == second
        ));
        assert_eq!(installation.owned()?.save_path.as_path(), save_dir);
        assert!(InstantGameConfig::load()?.games[0].launch_command.is_none());

        // Untagged ROMs remain selectable when no title ID matches.
        local.installations[0].launch_command = None;
        local.save()?;
        std::fs::remove_file(first)?;
        std::fs::remove_file(second)?;
        let _mock = MockQueue::new()
            .select_index(0)
            .confirm_no()
            .confirm_yes()
            .checklist_confirm(vec![])
            .guard();
        let command = ensure_launch_command(name, &GameState::load(name)?)?
            .context("No command configured for the selected ROM")?;
        assert!(command.contains(untagged.to_str().context("Invalid test ROM path")?));
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    fn game_state_with_path(name: &str, path: PathBuf, kind: PathContentKind) -> GameState {
        let mut game_config = InstantGameConfig::default();
        game_config.games.push(Game::new(name));
        let installations = InstallationsConfig {
            installations: vec![GameInstallation::with_kind(
                name,
                TildePath::new(path),
                kind,
            )],
            ..Default::default()
        };
        GameState {
            game_config,
            installations,
            needs_setup: false,
            launch_command: None,
            description: None,
            save_path: Some("configured save path".to_string()),
        }
    }

    #[test]
    fn save_directory_target_uses_parent_for_file_paths() {
        let installation = GameInstallation::with_kind(
            "Test Game",
            TildePath::new(PathBuf::from("/tmp/game/saves/slot1.sav")),
            PathContentKind::File,
        );

        assert_eq!(
            save_directory_target(installation.owned().unwrap()),
            PathBuf::from("/tmp/game/saves")
        );
    }

    #[test]
    fn save_directory_target_keeps_directory_paths() {
        let installation = GameInstallation::with_kind(
            "Test Game",
            TildePath::new(PathBuf::from("/tmp/game/saves")),
            PathContentKind::Directory,
        );

        assert_eq!(
            save_directory_target(installation.owned().unwrap()),
            PathBuf::from("/tmp/game/saves")
        );
    }

    #[test]
    fn save_directory_validation_rejects_missing_and_non_directory_paths() {
        let temp = tempfile::tempdir().unwrap();

        let error = validate_save_directory(&temp.path().join("missing")).unwrap_err();
        assert!(format!("{error:#}").contains("does not exist"), "{error:#}");

        let file = temp.path().join("save.dat");
        std::fs::write(&file, "save").unwrap();
        let error = validate_save_directory(&file).unwrap_err();
        assert!(
            format!("{error:#}").contains("not a directory"),
            "{error:#}"
        );

        validate_save_directory(temp.path()).unwrap();
    }

    #[test]
    fn yazi_prefers_the_current_terminal_and_requires_a_display_for_a_new_one() {
        assert_eq!(
            yazi_launch_mode(true, false),
            YaziLaunchMode::CurrentTerminal
        );
        assert_eq!(
            yazi_launch_mode(true, true),
            YaziLaunchMode::CurrentTerminal
        );
        assert_eq!(
            yazi_launch_mode(false, true),
            YaziLaunchMode::ExternalTerminal
        );
        assert_eq!(yazi_launch_mode(false, false), YaziLaunchMode::Unavailable);
    }

    #[test]
    #[serial_test::serial]
    fn missing_yazi_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let _path = crate::dot::test_util::EnvGuard::set("PATH", temp.path());

        let error = resolve_yazi_path().unwrap_err();
        assert!(
            format!("{error:#}").contains("`yazi` command was not found"),
            "{error:#}"
        );
    }

    #[test]
    fn open_save_directory_errors_are_shown_in_the_menu() {
        let temp = tempfile::tempdir().unwrap();
        let game_name = "Test Game";
        let state = game_state_with_path(
            game_name,
            temp.path().join("missing-saves"),
            PathContentKind::Directory,
        );
        let _mock = crate::menu_utils::MockQueue::new()
            .select_index(0)
            .message_ack()
            .guard();

        handle_open_save_directory_action(game_name, &state).unwrap();
        assert_eq!(crate::menu_utils::scripted_responses_remaining(), 0);
    }

    #[test]
    fn save_path_resolution_errors_are_shown_in_the_menu() {
        let temp = tempfile::tempdir().unwrap();
        let link = temp.path().join("save-link");
        std::os::unix::fs::symlink(temp.path().join("missing"), &link).unwrap();
        let state = game_state_with_path("Test Game", link, PathContentKind::Directory);
        let _mock = crate::menu_utils::MockQueue::new().message_ack().guard();

        handle_open_save_directory_action("Test Game", &state).unwrap();
        assert_eq!(crate::menu_utils::scripted_responses_remaining(), 0);
    }

    #[test]
    fn back_does_not_require_an_existing_save_directory() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");

        open_save_directory(SaveDirectoryOpenMethod::Back, &missing).unwrap();
    }
}
