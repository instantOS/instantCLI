use anyhow::Result;

use crate::game::operations::{GAME_MENU_SHORTCUT_NAME, desktop, steam};
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{
    ConfirmResult, DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder, MenuCursor,
};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

use super::game_menu_message;
use super::steam_guard::{MutationOutcome, run_steam_mutation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShortcutMenuEntry {
    AddMenuToSteam,
    AddMenuToDesktop,
    SyncGameShortcuts,
    Back,
}

impl FzfSelectable for ShortcutMenuEntry {
    fn fzf_display_text(&self) -> String {
        match self {
            Self::AddMenuToSteam => format!(
                "{} Add Menu to Steam",
                format_icon_colored(NerdFont::Steam, colors::SAPPHIRE)
            ),
            Self::AddMenuToDesktop => format!(
                "{} Add Menu to Desktop",
                format_icon_colored(NerdFont::Desktop, colors::MAUVE)
            ),
            Self::SyncGameShortcuts => format!(
                "{} Sync Game Shortcuts to Steam",
                format_icon_colored(NerdFont::Sync, colors::BLUE)
            ),
            Self::Back => format!("{} Back", format_back_icon()),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            Self::AddMenuToSteam => "add-menu-to-steam".to_string(),
            Self::AddMenuToDesktop => "add-menu-to-desktop".to_string(),
            Self::SyncGameShortcuts => "sync-game-shortcuts".to_string(),
            Self::Back => "back".to_string(),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        match self {
            Self::AddMenuToSteam => menu_steam_preview(),
            Self::AddMenuToDesktop => menu_desktop_preview(),
            Self::SyncGameShortcuts => sync_game_shortcuts_preview(),
            Self::Back => PreviewBuilder::new()
                .header(NerdFont::ArrowLeft, "Back")
                .text("Return to the game menu.")
                .build(),
        }
    }
}

fn menu_shortcut_status(added: bool, added_label: &str, missing_label: &str) -> String {
    if added {
        format!(
            "{} {}",
            format_icon_colored(NerdFont::Check, colors::GREEN),
            added_label
        )
    } else {
        format!(
            "{} {}",
            format_icon_colored(NerdFont::Info, colors::SUBTEXT0),
            missing_label
        )
    }
}

fn menu_steam_preview() -> FzfPreview {
    let is_in_steam = steam::is_game_in_steam(GAME_MENU_SHORTCUT_NAME).unwrap_or(false);
    let status_text =
        menu_shortcut_status(is_in_steam, "Steam shortcut added", "No Steam shortcut yet");

    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Steam, "Add Menu to Steam")
        .text("Add the game menu as a non-Steam shortcut.")
        .blank()
        .text(&status_text);

    if is_in_steam {
        builder = builder.subtext("Select to remove the shortcut.");
        if let Ok(Some(shortcut)) = steam::get_game_shortcut(GAME_MENU_SHORTCUT_NAME) {
            builder = builder
                .blank()
                .text("Current shortcut details:")
                .subtext(&format!("Exe:        {}", shortcut.exe))
                .subtext(&format!("Start dir:  {}", shortcut.start_dir));

            if !shortcut.launch_options.is_empty() {
                builder = builder.subtext(&format!("Options:    {}", shortcut.launch_options));
            }
        }
    }

    builder
        .blank()
        .text("Launches ins game menu in a terminal emulator")
        .text("directly from your Steam library.")
        .blank()
        .subtext(&format!(
            "Shortcuts are grouped in the Steam collection '{}'.",
            steam::INS_STEAM_COLLECTION_NAME
        ))
        .subtext("In Desktop Mode, Steam can be restarted around the change.")
        .subtext("Game Mode requires Steam to stay running.")
        .build()
}

fn menu_desktop_preview() -> FzfPreview {
    let is_on_desktop = desktop::is_game_on_desktop(GAME_MENU_SHORTCUT_NAME).unwrap_or(false);
    let status_text = menu_shortcut_status(
        is_on_desktop,
        "Desktop shortcut added",
        "No desktop shortcut yet",
    );

    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Desktop, "Add Menu to Desktop")
        .text("Create a desktop shortcut for the game menu.")
        .blank()
        .text(&status_text);

    if is_on_desktop {
        builder = builder.subtext("Select to remove the shortcut.");
        if let Ok(Some(path)) = desktop::get_game_desktop_path(GAME_MENU_SHORTCUT_NAME) {
            builder = builder
                .blank()
                .text("Current shortcut location:")
                .subtext(&path.display().to_string());
        }
    }

    builder
        .blank()
        .text("Launches ins game menu in a terminal emulator")
        .text("directly from your desktop.")
        .blank()
        .subtext("The shortcut will be placed on your Desktop if possible,")
        .subtext("otherwise in the applications menu.")
        .build()
}

fn sync_game_shortcuts_preview() -> FzfPreview {
    PreviewBuilder::new()
        .header(NerdFont::Sync, "Sync Game Shortcuts to Steam")
        .text("Synchronize Steam shortcuts for fully configured games.")
        .blank()
        .bullet("Add missing shortcuts for games with save setup and a launch command")
        .bullet("Refresh existing ins shortcuts")
        .bullet("Ask before removing stale ins shortcuts")
        .blank()
        .text(&format!(
            "Shortcuts are grouped in the Steam collection '{}'.",
            steam::INS_STEAM_COLLECTION_NAME
        ))
        .subtext("In Desktop Mode, Steam can be restarted around the change.")
        .subtext("Game Mode requires Steam to stay running.")
        .build()
}

pub(crate) fn manage_shortcuts_summary_preview() -> FzfPreview {
    let is_in_steam = steam::is_game_in_steam(GAME_MENU_SHORTCUT_NAME).unwrap_or(false);
    let is_on_desktop = desktop::is_game_on_desktop(GAME_MENU_SHORTCUT_NAME).unwrap_or(false);
    let steam_status =
        menu_shortcut_status(is_in_steam, "Steam shortcut added", "No Steam shortcut yet");
    let desktop_status = menu_shortcut_status(
        is_on_desktop,
        "Desktop shortcut added",
        "No desktop shortcut yet",
    );

    PreviewBuilder::new()
        .header(NerdFont::Link, "Manage Shortcuts")
        .text("Manage menu and game shortcuts for Steam and the desktop.")
        .blank()
        .text(&steam_status)
        .text(&desktop_status)
        .blank()
        .subtext("Select to add menu shortcuts or sync game shortcuts to Steam.")
        .build()
}

pub(super) fn run_shortcuts_menu() -> Result<()> {
    let entries = [
        ShortcutMenuEntry::AddMenuToSteam,
        ShortcutMenuEntry::AddMenuToDesktop,
        ShortcutMenuEntry::SyncGameShortcuts,
        ShortcutMenuEntry::Back,
    ];
    let mut cursor = MenuCursor::new();
    loop {
        let mut builder = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(HeaderBuilder::new(NerdFont::Link, "Manage Shortcuts").build())
            .prompt("Select")
            .responsive_layout();
        if let Some(index) = cursor.initial_index(&entries) {
            builder = builder.initial_index(index);
        }
        let selection = builder.items(entries.to_vec()).select_one()?;
        match selection {
            DialogOutcome::Submitted(item) => {
                cursor.update(&item, &entries);
                match item {
                    ShortcutMenuEntry::AddMenuToSteam => handle_menu_steam_action()?,
                    ShortcutMenuEntry::AddMenuToDesktop => handle_menu_desktop_action()?,
                    ShortcutMenuEntry::SyncGameShortcuts => handle_sync_game_shortcuts()?,
                    ShortcutMenuEntry::Back => return Ok(()),
                }
            }
            DialogOutcome::Cancelled => return Ok(()),
        }
    }
}

fn handle_menu_steam_action() -> Result<()> {
    if steam::is_game_in_steam(GAME_MENU_SHORTCUT_NAME).unwrap_or(false) {
        if FzfWrapper::builder()
            .gamepad_navigation(true)
            .confirm(format!(
                "'{}' is already in Steam.\n\nRemove it?",
                GAME_MENU_SHORTCUT_NAME
            ))
            .yes_text("Remove from Steam")
            .no_text("Keep it")
            .default_no()
            .confirm_dialog()?
            == ConfirmResult::Yes
            && let Some(MutationOutcome::Applied { value, restarted }) =
                run_steam_mutation("Removing the game menu shortcut updates Steam.", || {
                    steam::remove_game_from_steam(GAME_MENU_SHORTCUT_NAME)
                })?
        {
            match value {
                (true, _) => {
                    let msg = if restarted {
                        format!(
                            "Removed '{}' from Steam.\n\nSteam was restarted with the updated library.",
                            GAME_MENU_SHORTCUT_NAME
                        )
                    } else {
                        format!(
                            "Removed '{}' from Steam.\n\nStart Steam to update your library.",
                            GAME_MENU_SHORTCUT_NAME
                        )
                    };
                    game_menu_message(&msg)?;
                }
                (false, _) => {
                    game_menu_message(&format!(
                        "'{}' was not found in Steam (maybe already removed).",
                        GAME_MENU_SHORTCUT_NAME
                    ))?;
                }
            }
        }
    } else if let Some(MutationOutcome::Applied { value, restarted }) = run_steam_mutation(
        "Adding the game menu shortcut updates Steam.",
        steam::add_game_menu_to_steam,
    )? {
        match value {
            (true, _) => {
                let msg = if restarted {
                    format!(
                        "Added '{}' to Steam.\n\nSteam was restarted with the updated library.",
                        GAME_MENU_SHORTCUT_NAME
                    )
                } else {
                    format!(
                        "Added '{}' to Steam.\n\nStart Steam to see it in your library.",
                        GAME_MENU_SHORTCUT_NAME
                    )
                };
                game_menu_message(&msg)?;
            }
            (false, _) => {
                game_menu_message(&format!(
                    "'{}' is already in your Steam library.",
                    GAME_MENU_SHORTCUT_NAME
                ))?;
            }
        }
    }
    Ok(())
}

fn handle_menu_desktop_action() -> Result<()> {
    if desktop::is_game_on_desktop(GAME_MENU_SHORTCUT_NAME).unwrap_or(false) {
        if FzfWrapper::builder()
            .gamepad_navigation(true)
            .confirm(format!(
                "'{}' is already on the Desktop.\n\nRemove it?",
                GAME_MENU_SHORTCUT_NAME
            ))
            .yes_text("Remove from Desktop")
            .no_text("Keep it")
            .default_no()
            .confirm_dialog()?
            == ConfirmResult::Yes
        {
            match desktop::remove_game_from_desktop(GAME_MENU_SHORTCUT_NAME) {
                Ok(true) => game_menu_message(&format!(
                    "Removed '{}' from Desktop.",
                    GAME_MENU_SHORTCUT_NAME
                ))?,
                Ok(false) => game_menu_message(&format!(
                    "'{}' was not found on the Desktop (maybe already removed).",
                    GAME_MENU_SHORTCUT_NAME
                ))?,
                Err(e) => game_menu_message(&format!("Failed to remove from Desktop: {}", e))?,
            }
        }
    } else {
        match desktop::add_menu_to_desktop() {
            Ok((true, Some(path))) => {
                game_menu_message(&format!(
                    "Added '{}' to Desktop.\n\nLocation: {}",
                    GAME_MENU_SHORTCUT_NAME,
                    path.display()
                ))?;
            }
            Ok((true, None)) => {
                game_menu_message(&format!("Added '{}' to Desktop.", GAME_MENU_SHORTCUT_NAME))?;
            }
            Ok((false, _)) => {
                game_menu_message(&format!(
                    "'{}' is already on your Desktop.",
                    GAME_MENU_SHORTCUT_NAME
                ))?;
            }
            Err(e) => game_menu_message(&format!("Failed to add to Desktop: {}", e))?,
        }
    }
    Ok(())
}

fn sync_game_shortcuts_operation() -> Result<steam::GameShortcutSyncResult> {
    let plan = steam::plan_game_shortcut_sync()?;
    let remove_stale = if plan.stale_count() > 0 {
        let stale = plan.stale_shortcuts();
        let mut message = format!(
            "Found {} stale ins Steam shortcut{}:\n\n",
            stale.len(),
            if stale.len() == 1 { "" } else { "s" }
        );
        for shortcut in stale {
            message.push_str(&format!(
                "• {} — {}\n",
                shortcut.app_name,
                shortcut.reason.label()
            ));
        }
        message.push_str("\nRemove these stale shortcuts?\nChoose Keep to leave them in Steam.");
        FzfWrapper::builder()
            .gamepad_navigation(true)
            .confirm(message)
            .yes_text("Remove Stale Shortcuts")
            .no_text("Keep Them")
            .default_no()
            .confirm_dialog()?
            == ConfirmResult::Yes
    } else {
        false
    };
    steam::apply_game_shortcut_sync(&plan, remove_stale)
}

fn format_sync_result(result: &steam::GameShortcutSyncResult, restarted: bool) -> String {
    let mut lines = Vec::new();
    if result.added == 0 && result.refreshed == 0 && result.removed == 0 {
        if result.kept > 0 {
            lines.push(format!(
                "No shortcut changes applied. Kept {} stale shortcut{}.",
                result.kept,
                if result.kept == 1 { "" } else { "s" }
            ));
        } else {
            lines.push(
                "All fully configured games already have up-to-date Steam shortcuts.".to_string(),
            );
        }
    } else {
        lines.push("Synced game shortcuts with Steam.".to_string());
        lines.push(String::new());
        if result.added > 0 {
            lines.push(format!("Added: {}", result.added));
        }
        if result.refreshed > 0 {
            lines.push(format!("Refreshed: {}", result.refreshed));
        }
        if result.removed > 0 {
            lines.push(format!("Removed stale: {}", result.removed));
        }
        if result.kept > 0 {
            lines.push(format!("Stale kept: {}", result.kept));
        }
        if result.profiles_updated > 1 {
            lines.push(format!(
                "Steam profiles updated: {}",
                result.profiles_updated
            ));
        }
    }
    if result.collisions > 0 {
        lines.push(String::new());
        lines.push(format!(
            "Skipped {} game{} whose shortcut name already exists outside ins.",
            result.collisions,
            if result.collisions == 1 { "" } else { "s" }
        ));
    }
    if !result.skipped.is_empty() {
        lines.push(String::new());
        lines.push("Skipped games:".to_string());
        for skipped in &result.skipped {
            lines.push(format!("• {} — {}", skipped.name, skipped.reason.label()));
        }
    }
    if restarted {
        lines.push(String::new());
        lines.push("Steam was restarted with the updated library.".to_string());
    } else if result.profiles_updated > 0 || result.removed > 0 {
        lines.push(String::new());
        lines.push("Start Steam to load the updated shortcuts.".to_string());
    }
    lines.join("\n")
}

fn handle_sync_game_shortcuts() -> Result<()> {
    let Some(MutationOutcome::Applied { value, restarted }) = run_steam_mutation(
        "Syncing game shortcuts updates Steam's shortcut list and the ins collection.",
        sync_game_shortcuts_operation,
    )?
    else {
        return Ok(());
    };
    game_menu_message(&format_sync_result(&value, restarted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dot::test_util::EnvGuard;
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};
    use std::os::unix::fs::PermissionsExt;

    fn fake_pgrep(temp: &tempfile::TempDir) -> EnvGuard {
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let pgrep = bin.join("pgrep");
        std::fs::write(&pgrep, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&pgrep, std::fs::Permissions::from_mode(0o755)).unwrap();
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        EnvGuard::set("PATH", std::env::join_paths(paths).unwrap())
    }

    #[test]
    #[serial_test::serial]
    fn menu_shortcuts_are_removed_only_after_confirmation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        let desktop_dir = home.join("Desktop");
        let data_home = temp.path().join("data");
        std::fs::create_dir_all(&desktop_dir)?;
        std::fs::create_dir_all(&data_home)?;
        std::fs::create_dir_all(home.join(".local/share/Steam/userdata/123456"))?;

        let _home = EnvGuard::set("HOME", &home);
        let _desktop = EnvGuard::set("XDG_DESKTOP_DIR", &desktop_dir);
        let _data = EnvGuard::set("XDG_DATA_HOME", &data_home);
        let _path = fake_pgrep(&temp);

        assert!(steam::add_game_menu_to_steam()?.0);
        assert!(desktop::add_menu_to_desktop()?.0);
        let menu_shortcut =
            steam::get_game_shortcut(GAME_MENU_SHORTCUT_NAME)?.expect("menu shortcut should exist");
        assert!(menu_shortcut.launch_options.contains("--from-steam"));

        let _mock = MockQueue::new().confirm_no().confirm_no().guard();
        handle_menu_steam_action()?;
        handle_menu_desktop_action()?;
        assert_eq!(scripted_responses_remaining(), 0);
        assert!(steam::is_game_in_steam(GAME_MENU_SHORTCUT_NAME)?);
        assert!(desktop::is_game_on_desktop(GAME_MENU_SHORTCUT_NAME)?);
        drop(_mock);

        let _mock = MockQueue::new()
            .confirm_yes()
            .message_ack()
            .confirm_yes()
            .message_ack()
            .guard();
        handle_menu_steam_action()?;
        handle_menu_desktop_action()?;
        assert_eq!(scripted_responses_remaining(), 0);
        assert!(!steam::is_game_in_steam(GAME_MENU_SHORTCUT_NAME)?);
        assert!(!desktop::is_game_on_desktop(GAME_MENU_SHORTCUT_NAME)?);
        Ok(())
    }

    fn write_fake_pgrep(temp: &tempfile::TempDir, running: bool) -> EnvGuard {
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let pgrep = bin.join("pgrep");
        std::fs::write(
            &pgrep,
            if running {
                "#!/bin/sh\nexit 0\n"
            } else {
                "#!/bin/sh\nexit 1\n"
            },
        )
        .unwrap();
        std::fs::set_permissions(&pgrep, std::fs::Permissions::from_mode(0o755)).unwrap();
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        EnvGuard::set("PATH", std::env::join_paths(paths).unwrap())
    }

    fn game_sync_fixture(temp: &tempfile::TempDir) -> Result<()> {
        use crate::common::TildePath;
        use crate::game::config::{Game, GameInstallation, InstallationsConfig, InstantGameConfig};

        let save_path = temp.path().join("saves");
        let mut game = Game::new("Halo");
        game.launch_command = Some(crate::game::launch_command::LaunchCommand::from_shell(
            "true",
        ));
        InstantGameConfig {
            games: vec![game],
            ..Default::default()
        }
        .save()?;
        InstallationsConfig {
            installations: vec![GameInstallation::with_kind(
                "Halo",
                TildePath::new(save_path),
                crate::game::config::PathContentKind::Directory,
            )],
            ..Default::default()
        }
        .save()?;
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn sync_game_shortcuts_adds_missing_and_removes_confirmed_stale_shortcuts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".local/share/Steam/userdata/123456/config"))?;
        let _home = EnvGuard::set("HOME", &home);
        let config_home = temp.path().join("config");
        std::fs::create_dir_all(&config_home)?;
        let _config = EnvGuard::set("XDG_CONFIG_HOME", &config_home);
        let _path = write_fake_pgrep(&temp, false);
        game_sync_fixture(&temp)?;

        assert!(steam::add_game_to_steam("Old Game", "")?.0);
        let _mock = MockQueue::new().confirm_yes().message_ack().guard();
        handle_sync_game_shortcuts()?;
        assert_eq!(scripted_responses_remaining(), 0);
        assert!(steam::is_game_in_steam("Halo")?);
        assert!(!steam::is_game_in_steam("Old Game")?);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn sync_game_shortcuts_is_blocked_in_game_mode() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".local/share/Steam/userdata/123456/config"))?;
        let _home = EnvGuard::set("HOME", &home);
        let _desktop = EnvGuard::set("XDG_CURRENT_DESKTOP", "gamescope");
        let _session = EnvGuard::set("XDG_SESSION_DESKTOP", "gamescope");
        let _path = write_fake_pgrep(&temp, true);

        let _mock = MockQueue::new().message_ack().guard();
        handle_sync_game_shortcuts()?;
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }
}
