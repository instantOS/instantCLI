use anyhow::Result;

use crate::common::deps::KITTY;
use crate::common::package::{
    OptionalDependencyOutcome, OptionalDependencyQuestion, ensure_optional,
};
use crate::game::operations::steam::GameShortcutSyncResult;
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

/// Optional question tied to menu shortcut creation. The preference key is
/// scoped to this question and Kitty, not to Kitty globally.
static KITTY_MENU_PREVIEWS: OptionalDependencyQuestion = OptionalDependencyQuestion {
    id: "game_menu_shortcuts",
    dependency: &KITTY,
    title: "Kitty image previews",
    reason: "Kitty renders game menu image previews with the Kitty Graphics Protocol. Other terminals fall back to text or symbol previews.",
};

/// Ensure the preferred terminal for menu image previews is available before
/// creating a menu shortcut. Skipping or failing to install Kitty should not
/// prevent the shortcut from being added; the menu falls back to another
/// terminal.
fn ensure_kitty_for_menu() -> Result<OptionalDependencyOutcome> {
    ensure_optional(&KITTY_MENU_PREVIEWS)
}

fn append_terminal_fallback_note(
    message: &mut String,
    outcome: Option<&OptionalDependencyOutcome>,
) {
    let detail = match outcome {
        Some(
            OptionalDependencyOutcome::Installed | OptionalDependencyOutcome::AlreadyInstalled,
        )
        | None => return,
        Some(
            OptionalDependencyOutcome::SkippedNotNow
            | OptionalDependencyOutcome::SkippedByPreference,
        ) => "Kitty was not installed.".to_string(),
        Some(OptionalDependencyOutcome::NotAvailable { hint }) => {
            format!("Kitty is not available on this system. {hint}")
        }
        Some(OptionalDependencyOutcome::Failed { reason }) => {
            format!("Kitty could not be installed: {reason}")
        }
    };
    message.push_str(&format!(
        "\n\n{detail}\n\nThe game menu will use another terminal and image previews may be unavailable."
    ));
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
        let selection = builder.items(entries.to_vec()).padded().select_one()?;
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
            if value {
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
            } else {
                game_menu_message(&format!(
                    "'{}' was not found in Steam (maybe already removed).",
                    GAME_MENU_SHORTCUT_NAME
                ))?;
            }
        }
    } else {
        let can_mutate = !matches!(
            steam::file_write_access(),
            steam::FileWriteAccess::Blocked(_)
        );
        let kitty_outcome = if can_mutate {
            Some(ensure_kitty_for_menu()?)
        } else {
            None
        };
        let Some(MutationOutcome::Applied { value, restarted }) = run_steam_mutation(
            "Adding the game menu shortcut updates Steam.",
            steam::add_game_menu_to_steam,
        )?
        else {
            return Ok(());
        };
        if value {
            let mut msg = if restarted {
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
            append_terminal_fallback_note(&mut msg, kitty_outcome.as_ref());
            game_menu_message(&msg)?;
        } else {
            game_menu_message(&format!(
                "'{}' is already in your Steam library.",
                GAME_MENU_SHORTCUT_NAME
            ))?;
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
        let kitty_outcome = ensure_kitty_for_menu()?;
        match desktop::add_menu_to_desktop() {
            Ok((true, Some(path))) => {
                let mut msg = format!(
                    "Added '{}' to Desktop.\n\nLocation: {}",
                    GAME_MENU_SHORTCUT_NAME,
                    path.display()
                );
                append_terminal_fallback_note(&mut msg, Some(&kitty_outcome));
                game_menu_message(&msg)?;
            }
            Ok((true, None)) => {
                let mut msg = format!("Added '{}' to Desktop.", GAME_MENU_SHORTCUT_NAME);
                append_terminal_fallback_note(&mut msg, Some(&kitty_outcome));
                game_menu_message(&msg)?;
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

#[derive(Clone)]
struct SyncResultItem {
    key: String,
    display: String,
    preview: FzfPreview,
}

impl SyncResultItem {
    fn new(key: String, display: String, preview: FzfPreview) -> Self {
        Self {
            key,
            display,
            preview,
        }
    }
}

impl FzfSelectable for SyncResultItem {
    fn fzf_display_text(&self) -> String {
        self.display.clone()
    }

    fn fzf_key(&self) -> String {
        self.key.clone()
    }

    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

fn sync_result_items(result: &GameShortcutSyncResult) -> Vec<SyncResultItem> {
    let mut items = Vec::new();
    for (index, name) in result.added.iter().enumerate() {
        items.push(SyncResultItem::new(
            format!("added-{index}"),
            format!(
                "{} Added       {}",
                format_icon_colored(NerdFont::Check, colors::GREEN),
                name
            ),
            PreviewBuilder::new()
                .header(NerdFont::Steam, "Added to Steam")
                .text(&format!("Added '{}' as a Steam shortcut.", name))
                .blank()
                .text(&format!(
                    "Included in the '{}' Steam collection.",
                    steam::INS_STEAM_COLLECTION_NAME
                ))
                .build(),
        ));
    }
    for (index, name) in result.refreshed.iter().enumerate() {
        items.push(SyncResultItem::new(
            format!("refreshed-{index}"),
            format!(
                "{} Refreshed   {}",
                format_icon_colored(NerdFont::Refresh, colors::BLUE),
                name
            ),
            PreviewBuilder::new()
                .header(NerdFont::Refresh, "Refreshed shortcut")
                .text(&format!(
                    "Updated the existing Steam shortcut for '{}'.",
                    name
                ))
                .blank()
                .text("Its executable, start directory, launch options, or ins tag changed.")
                .build(),
        ));
    }
    for (index, shortcut) in result.removed.iter().enumerate() {
        items.push(SyncResultItem::new(
            format!("removed-{index}"),
            format!(
                "{} Removed     {} — {}",
                format_icon_colored(NerdFont::Trash, colors::RED),
                shortcut.app_name,
                shortcut.reason.label()
            ),
            PreviewBuilder::new()
                .header(NerdFont::Trash, "Removed stale shortcut")
                .text(&format!("Removed '{}' from Steam.", shortcut.app_name))
                .blank()
                .text(&format!("Reason: {}", shortcut.reason.label()))
                .build(),
        ));
    }
    for (index, shortcut) in result.kept.iter().enumerate() {
        items.push(SyncResultItem::new(
            format!("kept-{index}"),
            format!(
                "{} Kept        {} — {}",
                format_icon_colored(NerdFont::Flag, colors::YELLOW),
                shortcut.app_name,
                shortcut.reason.label()
            ),
            PreviewBuilder::new()
                .header(NerdFont::Flag, "Kept stale shortcut")
                .text(&format!("Kept '{}' in Steam.", shortcut.app_name))
                .blank()
                .text(&format!(
                    "Reason it was flagged: {}",
                    shortcut.reason.label()
                ))
                .subtext("It will be offered for removal again on the next sync.")
                .build(),
        ));
    }
    for (index, name) in result.collisions.iter().enumerate() {
        items.push(SyncResultItem::new(
            format!("collision-{index}"),
            format!(
                "{} Skipped     {} — shortcut exists outside ins",
                format_icon_colored(NerdFont::Warning, colors::YELLOW),
                name
            ),
            PreviewBuilder::new()
                .header(NerdFont::Warning, "Shortcut name already in use")
                .text(&format!(
                    "Skipped '{}' because a Steam shortcut with that name already exists outside ins.",
                    name
                ))
                .blank()
                .subtext("Remove or rename the existing shortcut to let ins manage it.")
                .build(),
        ));
    }
    for (index, skipped) in result.skipped.iter().enumerate() {
        items.push(SyncResultItem::new(
            format!("skipped-{index}"),
            format!(
                "{} Skipped     {} — {}",
                format_icon_colored(NerdFont::Info, colors::SUBTEXT0),
                skipped.name,
                skipped.reason.label()
            ),
            PreviewBuilder::new()
                .header(NerdFont::Info, "Skipped game")
                .text(&format!("Skipped '{}'.", skipped.name))
                .blank()
                .text(&format!("Reason: {}", skipped.reason.label()))
                .build(),
        ));
    }
    items.push(SyncResultItem::new(
        "done".to_string(),
        format!(
            "{} Done",
            format_icon_colored(NerdFont::Check, colors::GREEN)
        ),
        PreviewBuilder::new()
            .header(NerdFont::Check, "Done")
            .text("Close the sync summary.")
            .build(),
    ));
    items
}

fn sync_result_header(
    result: &GameShortcutSyncResult,
    restarted: bool,
) -> crate::menu_utils::Header {
    let mut builder = HeaderBuilder::new(NerdFont::Sync, "Sync Game Shortcuts to Steam")
        .field("Added", result.added.len().to_string())
        .field("Refreshed", result.refreshed.len().to_string())
        .field("Removed", result.removed.len().to_string());
    if !result.kept.is_empty() {
        builder = builder.field("Kept", result.kept.len().to_string());
    }
    let skipped = result.collisions.len() + result.skipped.len();
    if skipped > 0 {
        builder = builder.field("Skipped", skipped.to_string());
    }
    if result.profiles_updated > 1 {
        builder = builder.field("Profiles", result.profiles_updated.to_string());
    }
    if restarted {
        builder = builder.subtitle("Steam was restarted with the updated shortcuts.");
    } else if result.profiles_updated > 0 {
        builder = builder.subtitle("Start Steam to load the updated shortcuts.");
    }
    builder
        .subtitle("Use arrows to inspect entries; select Done or press Esc to close.")
        .build()
}

fn show_sync_result(result: &GameShortcutSyncResult, restarted: bool) -> Result<()> {
    if !result.has_changes() {
        let mut message = "All fully configured games already have up-to-date Steam shortcuts.";
        if restarted {
            message = "All fully configured games already have up-to-date Steam shortcuts.\n\nSteam was restarted.";
        }
        return game_menu_message(message);
    }
    let items = sync_result_items(result);
    let header = sync_result_header(result, restarted);
    let done_index = items.len().saturating_sub(1);
    let mut focus_done = false;
    loop {
        let mut builder = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(header.clone())
            .prompt("Select")
            .responsive_layout();
        if focus_done {
            builder = builder.initial_index(done_index);
        }
        match builder.items(items.clone()).padded().select_one()? {
            DialogOutcome::Submitted(item) if item.key == "done" => return Ok(()),
            DialogOutcome::Submitted(_) => focus_done = true,
            DialogOutcome::Cancelled => return Ok(()),
        }
    }
}

fn handle_sync_game_shortcuts() -> Result<()> {
    // Planning is read-only. When Steam is running in Desktop Mode, avoid
    // asking to restart it unless the sync would actually change something.
    if steam::file_write_access() == steam::FileWriteAccess::NeedsRestart {
        let plan = steam::inspect_game_shortcut_sync()?;
        if !plan.needs_steam_mutation() {
            let result = plan.summarize(false);
            return show_sync_result(&result, false);
        }
    }
    let Some(MutationOutcome::Applied { value, restarted }) = run_steam_mutation(
        "Syncing game shortcuts updates Steam's shortcut list and the ins collection.",
        sync_game_shortcuts_operation,
    )?
    else {
        return Ok(());
    };
    show_sync_result(&value, restarted)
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

    fn fake_pgrep_and_kitty(temp: &tempfile::TempDir) -> EnvGuard {
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, script) in [
            ("pgrep", "#!/bin/sh\nexit 1\n"),
            ("kitty", "#!/bin/sh\nexit 0\n"),
        ] {
            let path = bin.join(name);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        EnvGuard::set("PATH", std::env::join_paths(paths).unwrap())
    }

    #[test]
    #[serial_test::serial]
    fn adding_menu_shortcuts_ensures_kitty_and_creates_shortcuts() -> Result<()> {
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
        let _path = fake_pgrep_and_kitty(&temp);

        let _mock = MockQueue::new().message_ack().message_ack().guard();
        handle_menu_steam_action()?;
        handle_menu_desktop_action()?;
        assert_eq!(scripted_responses_remaining(), 0);
        assert!(steam::is_game_in_steam(GAME_MENU_SHORTCUT_NAME)?);
        assert!(desktop::is_game_on_desktop(GAME_MENU_SHORTCUT_NAME)?);
        Ok(())
    }

    #[test]
    fn fallback_note_is_only_added_when_kitty_is_unavailable() {
        let mut ready = "Added".to_string();
        append_terminal_fallback_note(
            &mut ready,
            Some(&OptionalDependencyOutcome::AlreadyInstalled),
        );
        assert_eq!(ready, "Added");

        let mut skipped = "Added".to_string();
        append_terminal_fallback_note(
            &mut skipped,
            Some(&OptionalDependencyOutcome::SkippedNotNow),
        );
        assert!(skipped.contains("Kitty was not installed"));

        let mut unavailable = "Added".to_string();
        append_terminal_fallback_note(
            &mut unavailable,
            Some(&OptionalDependencyOutcome::NotAvailable {
                hint: "Try `mise use -g kitty`".to_string(),
            }),
        );
        assert!(unavailable.contains("Kitty is not available on this system"));
        assert!(unavailable.contains("Try `mise use -g kitty`"));

        let mut failed = "Added".to_string();
        append_terminal_fallback_note(
            &mut failed,
            Some(&OptionalDependencyOutcome::Failed {
                reason: "network error".to_string(),
            }),
        );
        assert!(failed.contains("Kitty could not be installed: network error"));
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

        assert!(steam::add_game_menu_to_steam()?);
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

        assert!(steam::add_game_to_steam("Old Game", "")?);
        let _mock = MockQueue::new()
            .confirm_yes()
            .select_index(0)
            .select_index(2)
            .guard();
        handle_sync_game_shortcuts()?;
        assert_eq!(scripted_responses_remaining(), 0);
        assert!(steam::is_game_in_steam("Halo")?);
        assert!(!steam::is_game_in_steam("Old Game")?);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn sync_game_shortcuts_skips_steam_restart_when_up_to_date() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        std::fs::create_dir_all(home.join(".local/share/Steam/userdata/123456/config"))?;
        let _home = EnvGuard::set("HOME", &home);
        let config_home = temp.path().join("config");
        std::fs::create_dir_all(&config_home)?;
        let _config = EnvGuard::set("XDG_CONFIG_HOME", &config_home);
        let _desktop = EnvGuard::set("XDG_CURRENT_DESKTOP", "KDE");
        let _session = EnvGuard::set("XDG_SESSION_DESKTOP", "KDE");

        let marker = temp.path().join("steam-running");
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin)?;
        let pgrep = bin.join("pgrep");
        std::fs::write(
            &pgrep,
            format!(
                "#!/bin/sh\nif [ -f {} ]; then exit 0; else exit 1; fi\n",
                crate::common::shell::shell_quote(&marker.to_string_lossy())
            ),
        )?;
        std::fs::set_permissions(&pgrep, std::fs::Permissions::from_mode(0o755))?;
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        let _path = EnvGuard::set("PATH", std::env::join_paths(paths)?);

        game_sync_fixture(&temp)?;
        // Write the up-to-date shortcut while Steam is reported as closed.
        assert!(steam::add_game_to_steam("Halo", "")?);
        std::fs::write(&marker, "")?;

        let _mock = MockQueue::new().message_ack().guard();
        handle_sync_game_shortcuts()?;
        assert_eq!(scripted_responses_remaining(), 0);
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
    #[test]
    fn sync_result_items_list_all_change_titles_and_reasons() {
        let result = steam::GameShortcutSyncResult {
            profiles_updated: 1,
            added: vec!["Halo".into()],
            refreshed: vec!["Hollow Knight".into()],
            removed: vec![steam::StaleShortcut {
                app_name: "Old Game (ins)".into(),
                reason: steam::StaleReason::NoLongerTracked,
            }],
            kept: vec![steam::StaleShortcut {
                app_name: "Kept Game (ins)".into(),
                reason: steam::StaleReason::MissingSaveSetup,
            }],
            collisions: vec!["Unmanaged Game".into()],
            skipped: vec![steam::SkippedGame {
                name: "No Command".into(),
                reason: steam::SkippedReason::MissingLaunchCommand,
            }],
        };
        let items = sync_result_items(&result);
        let texts: Vec<String> = items
            .iter()
            .map(|item| crate::ui::text::strip_ansi(&item.fzf_display_text()))
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Added") && text.contains("Halo"))
        );
        assert!(
            texts
                .iter()
                .any(|text| text.contains("Refreshed") && text.contains("Hollow Knight"))
        );
        assert!(texts.iter().any(|text| {
            text.contains("Removed")
                && text.contains("Old Game (ins)")
                && text.contains("no longer tracked")
        }));
        assert!(texts.iter().any(|text| {
            text.contains("Kept")
                && text.contains("Kept Game (ins)")
                && text.contains("save setup missing")
        }));
        assert!(texts.iter().any(|text| {
            text.contains("Skipped")
                && text.contains("Unmanaged Game")
                && text.contains("outside ins")
        }));
        assert!(texts.iter().any(|text| {
            text.contains("Skipped")
                && text.contains("No Command")
                && text.contains("launch command missing")
        }));
        assert!(texts.last().is_some_and(|text| text.ends_with("Done")));
    }
}
