use crate::common::shell::{current_exe_command, shell_quote};
use crate::game::launch_command::{LaunchCommand, preview as launch_preview};
use crate::game::operations::{desktop, steam};
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::FzfSelectable;
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

use super::launcher_tools::LauncherTool;
use super::state::GameState;

/// Game action selection
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GameAction {
    Launch,
    Tool(LauncherTool),
    Edit,
    OpenSaveDirectory,
    Setup,
    Move,
    Sync,
    Checkpoint,
    AddToSteam,
    AddToDesktop,
    Remove,
    Back,
}

impl std::fmt::Display for GameAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GameAction::Tool(tool) => f.write_str(tool.key()),
            GameAction::Launch => write!(f, "launch"),
            GameAction::Edit => write!(f, "edit"),
            GameAction::OpenSaveDirectory => write!(f, "open-save-directory"),
            GameAction::Setup => write!(f, "setup"),
            GameAction::Move => write!(f, "move"),
            GameAction::Sync => write!(f, "sync"),
            GameAction::Checkpoint => write!(f, "checkpoint"),
            GameAction::AddToSteam => write!(f, "add-to-steam"),
            GameAction::AddToDesktop => write!(f, "add-to-desktop"),
            GameAction::Remove => write!(f, "remove"),
            GameAction::Back => write!(f, "back"),
        }
    }
}

#[derive(Clone)]
pub(super) struct GameActionItem {
    display: String,
    pub(super) action: GameAction,
    preview: FzfPreview,
    keywords: Vec<&'static str>,
}

impl FzfSelectable for GameActionItem {
    fn fzf_display_text(&self) -> String {
        self.display.clone()
    }

    fn fzf_key(&self) -> String {
        self.action.to_string()
    }

    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }

    fn fzf_search_keywords(&self) -> &[&str] {
        &self.keywords
    }
}

/// Build the game action menu items
pub(super) fn build_action_menu(game_name: &str, state: &GameState) -> Vec<GameActionItem> {
    let mut actions: Vec<GameActionItem> = Vec::new();

    if state.needs_setup {
        actions.push(action_setup_item(game_name));
    }

    actions.push(action_launch_item(game_name, state));
    actions.push(action_edit_item(game_name, state));

    if let Some(raw) = &state.launch_command {
        let kind = LaunchCommand::from_shell(raw).parsed().kind;
        for tool in LauncherTool::for_launch(kind) {
            let title = tool.title();
            actions.push(GameActionItem {
                display: format!(
                    "{} {title}",
                    format_icon_colored(NerdFont::Wrench, colors::LAVENDER)
                ),
                keywords: vec![tool.key(), "settings"],
                preview: PreviewBuilder::new()
                    .header(NerdFont::Wrench, &title)
                    .text(&tool.description())
                    .build(),
                action: GameAction::Tool(tool),
            });
        }
    }

    if !state.needs_setup {
        if let Some(path) = &state.save_path {
            actions.push(action_open_save_item(game_name, path));
            actions.push(action_move_item(game_name, path));
        }
        actions.push(action_sync_item(game_name));
        actions.push(action_checkpoint_item(game_name));
    }

    if state.launch_command.is_some() {
        actions.push(action_steam_item(game_name));
        actions.push(action_desktop_item(game_name));
    }

    if state
        .game_config
        .games
        .iter()
        .any(|game| game.name.0 == game_name)
    {
        actions.push(action_remove_item(game_name));
    }
    actions.push(action_back_item());
    actions
}

fn action_setup_item(game_name: &str) -> GameActionItem {
    GameActionItem {
        display: format!(
            "{} Set up saves",
            format_icon_colored(NerdFont::Wrench, colors::LAVENDER)
        ),
        action: GameAction::Setup,
        preview: PreviewBuilder::new()
            .header(NerdFont::Wrench, "Set Up Saves")
            .text(&format!(
                "Choose where {game_name} stores its saves on this device to enable backups."
            ))
            .build(),
        keywords: vec![],
    }
}

fn action_launch_item(game_name: &str, state: &GameState) -> GameActionItem {
    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Rocket, "Launch Game")
        .text(&if state.needs_setup {
            format!("Launch {game_name} without save backups. You will be asked to confirm, then offered save setup after exit.")
        } else {
            format!("Launch {game_name} with automatic save sync.")
        });

    if let Some(cmd) = &state.launch_command {
        let command = LaunchCommand::from_shell(cmd.clone());
        builder = launch_preview::append_preview(builder.blank(), &command);
    } else {
        builder = builder
            .blank()
            .subtext("Choose Launch to set up a launch command.");
    }

    GameActionItem {
        display: format!(
            "{} Launch{}",
            format_icon_colored(NerdFont::Rocket, colors::GREEN),
            if state.needs_setup {
                " without backups"
            } else {
                ""
            }
        ),
        action: GameAction::Launch,
        preview: builder.build(),
        keywords: vec!["play", "start", "run"],
    }
}

fn action_edit_item(game_name: &str, state: &GameState) -> GameActionItem {
    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Edit, "Edit Configuration")
        .text(&format!("Edit configuration for '{}'", game_name))
        .blank()
        .separator()
        .blank()
        .line(colors::MAUVE, Some(NerdFont::FileConfig), "games.toml")
        .field_indented(
            "Description",
            state.description.as_deref().unwrap_or("<not set>"),
        )
        .field_indented(
            "Launch Command",
            state.launch_command.as_deref().unwrap_or("<not set>"),
        );

    if let Some(command) = state.launch_command.as_deref() {
        let command = LaunchCommand::from_shell(command);
        for detail in launch_preview::details(&command) {
            builder = builder.bullet(&format!("{}: {}", detail.label, detail.value));
        }
    }

    if let Some(path) = &state.save_path {
        builder = builder
            .blank()
            .line(colors::MAUVE, Some(NerdFont::Desktop), "installations.toml")
            .field_indented("Save Path", path);
    } else {
        builder = builder
            .blank()
            .subtext("Choose Set up saves to add a save path on this device.");
    }

    GameActionItem {
        display: format!(
            "{} Edit",
            format_icon_colored(NerdFont::Edit, colors::SAPPHIRE)
        ),
        action: GameAction::Edit,
        preview: builder.build(),
        keywords: vec!["change", "modify", "configure", "settings"],
    }
}

fn action_open_save_item(game_name: &str, path: &str) -> GameActionItem {
    GameActionItem {
        display: format!(
            "{} Open Save Directory",
            format_icon_colored(NerdFont::FolderOpen, colors::GREEN)
        ),
        action: GameAction::OpenSaveDirectory,
        preview: PreviewBuilder::new()
            .header(NerdFont::FolderOpen, "Open Save Directory")
            .text(&format!("Open the save location for '{}'.", game_name))
            .blank()
            .field("Configured path", path)
            .blank()
            .text("Choose how to open it:")
            .bullet("yazi file manager")
            .bullet("Terminal window in that directory")
            .bullet("Default desktop application via xdg-open")
            .build(),
        keywords: vec!["folder", "browse", "explore", "files"],
    }
}

fn action_move_item(game_name: &str, path: &str) -> GameActionItem {
    GameActionItem {
        display: format!(
            "{} Change Save Path",
            format_icon_colored(NerdFont::Folder, colors::LAVENDER)
        ),
        action: GameAction::Move,
        preview: PreviewBuilder::new()
            .header(NerdFont::Folder, "Change Save Path")
            .text(&format!("Select a new save location for '{}'.", game_name))
            .blank()
            .subtext("This updates where the game manager looks for saves.")
            .subtext("Files are not moved automatically.")
            .blank()
            .field("Current path", path)
            .build(),
        keywords: vec![],
    }
}

fn action_sync_item(game_name: &str) -> GameActionItem {
    GameActionItem {
        display: format!(
            "{} Sync Now",
            format_icon_colored(NerdFont::CloudSync, colors::BLUE)
        ),
        action: GameAction::Sync,
        // fzf runs this asynchronously only while the item is highlighted.
        // The preview streams local stats before querying the repository.
        preview: FzfPreview::Command(format!(
            "{} preview --id game-sync --key {}",
            current_exe_command(),
            shell_quote(game_name)
        )),
        keywords: vec!["sync", "backup", "restore", "upload", "download"],
    }
}

fn action_checkpoint_item(game_name: &str) -> GameActionItem {
    GameActionItem {
        display: format!(
            "{} Checkpoint",
            format_icon_colored(NerdFont::Clock, colors::YELLOW)
        ),
        action: GameAction::Checkpoint,
        preview: PreviewBuilder::new()
            .header(NerdFont::Clock, "Restore Checkpoint")
            .text(&format!(
                "Browse and restore from a past checkpoint for '{}'.",
                game_name
            ))
            .blank()
            .text("View all available snapshots and select one to restore.")
            .text("If local saves are newer, you will be warned before overwriting.")
            .build(),
        keywords: vec!["snapshot"],
    }
}

fn action_steam_item(game_name: &str) -> GameActionItem {
    let is_in_steam = steam::is_game_in_steam(game_name).unwrap_or(false);
    let status_text = if is_in_steam {
        format!(
            "{} Steam shortcut added",
            format_icon_colored(NerdFont::Check, colors::GREEN)
        )
    } else {
        format!(
            "{} No Steam shortcut yet",
            format_icon_colored(NerdFont::Info, colors::SUBTEXT0)
        )
    };

    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Steam, "Add to Steam")
        .text(&format!("Manage Steam shortcut for '{}'.", game_name))
        .blank()
        .text(&status_text);

    if is_in_steam && let Ok(Some(shortcut)) = steam::get_game_shortcut(game_name) {
        builder = builder.blank().text("Current shortcut details:");
        builder = builder
            .subtext(&format!("Exe:        {}", shortcut.exe))
            .subtext(&format!("Start dir:  {}", shortcut.start_dir));

        if !shortcut.launch_options.is_empty() {
            builder = builder.subtext(&format!("Options:    {}", shortcut.launch_options));
        }

        let full_cmd = if shortcut.launch_options.is_empty() {
            shortcut.exe.clone()
        } else {
            format!("{} {}", shortcut.exe, shortcut.launch_options)
        };
        builder = builder
            .blank()
            .subtext(&format!("Full command: {}", full_cmd));
    }

    let preview = builder
        .blank()
        .text("The shortcut launches the game through ins and syncs saves when backups are set up.")
        .blank()
        .subtext(&format!(
            "Shortcuts are grouped in the Steam collection '{}'.",
            steam::INS_STEAM_COLLECTION_NAME
        ))
        .subtext("Note: Restart Steam after adding to see the shortcut.")
        .build();

    GameActionItem {
        display: format!(
            "{} Add to Steam",
            format_icon_colored(NerdFont::Steam, colors::SAPPHIRE)
        ),
        action: GameAction::AddToSteam,
        preview,
        keywords: vec![],
    }
}

fn action_desktop_item(game_name: &str) -> GameActionItem {
    let is_on_desktop = desktop::is_game_on_desktop(game_name).unwrap_or(false);
    let status_text = if is_on_desktop {
        format!(
            "{} Desktop shortcut added",
            format_icon_colored(NerdFont::Check, colors::GREEN)
        )
    } else {
        format!(
            "{} No desktop shortcut yet",
            format_icon_colored(NerdFont::Info, colors::SUBTEXT0)
        )
    };

    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Desktop, "Add to Desktop")
        .text(&format!("Manage desktop shortcut for '{}'.", game_name))
        .blank()
        .text(&status_text);

    if is_on_desktop && let Ok(Some(path)) = desktop::get_game_desktop_path(game_name) {
        builder = builder
            .blank()
            .text("Current shortcut location:")
            .subtext(&path.display().to_string());
    }

    let preview = builder
        .blank()
        .text("The shortcut launches the game through ins and syncs saves when backups are set up.")
        .blank()
        .subtext("The shortcut will be placed on your Desktop if possible,")
        .subtext("otherwise in the applications menu.")
        .build();

    GameActionItem {
        display: format!(
            "{} Add to Desktop",
            format_icon_colored(NerdFont::Desktop, colors::MAUVE)
        ),
        action: GameAction::AddToDesktop,
        preview,
        keywords: vec!["shortcut", "launcher"],
    }
}

fn action_remove_item(game_name: &str) -> GameActionItem {
    GameActionItem {
        display: format!(
            "{} Remove from tracking",
            format_icon_colored(NerdFont::Trash, colors::RED)
        ),
        action: GameAction::Remove,
        preview: PreviewBuilder::new()
            .header(NerdFont::Trash, "Remove from tracking")
            .text(&format!(
                "Remove '{game_name}' and its save-path mapping from ins."
            ))
            .blank()
            .text("Installed game files, local saves, backups, and shortcuts are kept.")
            .build(),
        keywords: vec!["delete", "untrack"],
    }
}

fn action_back_item() -> GameActionItem {
    GameActionItem {
        display: format!("{} Back", format_back_icon()),
        action: GameAction::Back,
        preview: PreviewBuilder::new()
            .header(NerdFont::ArrowLeft, "Back")
            .text("Return to game selection.")
            .build(),
        keywords: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::config::{InstallationsConfig, InstantGameConfig};

    fn state(needs_setup: bool) -> GameState {
        GameState {
            game_config: InstantGameConfig::default(),
            installations: InstallationsConfig::default(),
            needs_setup,
            launch_command: None,
            description: None,
            save_path: None,
        }
    }

    #[test]
    fn launcher_tools_are_independent_of_save_setup() {
        for needs_setup in [true, false] {
            let mut game = state(needs_setup);
            for (raw, expected) in [
                ("./play", None),
                ("steam steam://rungameid/42", Some("steam-properties")),
                ("WINEPREFIX=/prefix umu-run game.exe", Some("winecfg")),
                ("mgba-qt example.gba", Some("open-emulator")),
            ] {
                game.launch_command = Some(raw.into());
                let menu = build_action_menu("Test Game", &game);
                let keys = menu.iter().filter_map(|item| match &item.action {
                    GameAction::Tool(tool) => Some(tool.key()),
                    _ => None,
                });
                assert!(keys.eq(expected), "{raw}");
            }
        }
    }

    #[test]
    fn sync_action_is_available_once_saves_are_configured() {
        let configured = build_action_menu("Test Game", &state(false));
        let sync_item = configured
            .iter()
            .find(|item| item.action == GameAction::Sync)
            .expect("configured saves offer a sync action");
        match &sync_item.preview {
            FzfPreview::Command(command) => {
                assert!(command.contains("--id game-sync"));
                assert!(command.contains("Test Game"));
            }
            other => panic!("sync preview should be asynchronous, got {other:?}"),
        }

        let not_configured = build_action_menu("Test Game", &state(true));
        assert!(
            !not_configured
                .iter()
                .any(|item| item.action == GameAction::Sync)
        );
    }
}
