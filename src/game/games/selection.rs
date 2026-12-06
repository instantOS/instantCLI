use crate::game::config::{Game, InstallationsConfig, InstantGameConfig, PathContentKind};
use crate::game::frecency::LaunchHistory;
use crate::game::menu::sort::{GameSort, sort_games};
use crate::game::utils::save_files::{
    format_file_size, format_system_time_for_display, get_save_directory_info,
};
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{
    DialogOutcome, FzfSelectable, FzfWrapper, GamepadButton, HeaderBuilder, MenuCursor, MenuSort,
    SortRequested, choose_sort, sort_keybind,
};
use crate::preview::{PreviewId, preview_command};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored, format_with_color};
use crate::ui::nerd_font::NerdFont;
use anyhow::{Context, Result};

/// Menu entry for game selection - can be a game or a special action
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameMenuEntry {
    Game(String, bool), // name, is_installed (has local installation)
    AddGame,
    SetupGames,
    SyncAll,
    AddMenuToSteam,
    AddMenuToDesktop,
    CloseMenu,
}

impl FzfSelectable for GameMenuEntry {
    fn fzf_display_text(&self) -> String {
        match self {
            GameMenuEntry::Game(name, is_installed) => {
                let badge = if *is_installed {
                    format!(" {}", format_with_color("[installed]", colors::GREEN))
                } else {
                    format!(
                        " {}",
                        format_with_color("[backups not configured]", colors::YELLOW)
                    )
                };
                format!(
                    "{} {}{}",
                    format_icon_colored(NerdFont::Gamepad, colors::MAUVE),
                    name,
                    badge
                )
            }
            GameMenuEntry::AddGame => {
                format!(
                    "{} Add Game",
                    format_icon_colored(NerdFont::Plus, colors::GREEN)
                )
            }
            GameMenuEntry::SetupGames => {
                format!(
                    "{} Set Up Games from Repository",
                    format_icon_colored(NerdFont::Wrench, colors::PEACH)
                )
            }
            GameMenuEntry::SyncAll => {
                format!(
                    "{} Sync All",
                    format_icon_colored(NerdFont::CloudSync, colors::BLUE)
                )
            }
            GameMenuEntry::AddMenuToSteam => {
                format!(
                    "{} Add Menu to Steam",
                    format_icon_colored(NerdFont::Steam, colors::SAPPHIRE)
                )
            }
            GameMenuEntry::AddMenuToDesktop => {
                format!(
                    "{} Add Menu to Desktop",
                    format_icon_colored(NerdFont::Desktop, colors::MAUVE)
                )
            }
            GameMenuEntry::CloseMenu => format!("{} Close Menu", format_back_icon()),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            GameMenuEntry::Game(name, _) => name.clone(),
            GameMenuEntry::AddGame => "!__add_game__".to_string(),
            GameMenuEntry::SetupGames => "!__setup_games__".to_string(),
            GameMenuEntry::SyncAll => "!__sync_all__".to_string(),
            GameMenuEntry::AddMenuToSteam => "!__add_menu_to_steam__".to_string(),
            GameMenuEntry::AddMenuToDesktop => "!__add_menu_to_desktop__".to_string(),
            GameMenuEntry::CloseMenu => "!__close_menu__".to_string(),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        use crate::ui::preview::PreviewBuilder;

        match self {
            // fzf runs this only for the highlighted game. Preparing the list
            // must not load both configs and walk every game's save directory.
            GameMenuEntry::Game(_, _) => FzfPreview::Command(preview_command(PreviewId::GameInfo)),
            GameMenuEntry::AddGame => PreviewBuilder::new()
                .header(NerdFont::Plus, "Add Game")
                .text("Add a new game to track.")
                .blank()
                .text("This will guide you through:")
                .bullet("Setting a game name and description")
                .bullet("Configuring the launch command")
                .bullet("Selecting the save data location")
                .build(),
            GameMenuEntry::SetupGames => PreviewBuilder::new()
                .header(NerdFont::Wrench, "Set Up Games from Repository")
                .text("Configure games that need setup.")
                .blank()
                .text("This helps with:")
                .bullet("Games registered but missing save paths")
                .bullet("Games with pending dependencies")
                .bullet("Restoring games from backups")
                .build(),
            GameMenuEntry::SyncAll => PreviewBuilder::new()
                .header(NerdFont::CloudSync, "Sync All Games")
                .text("Sync save data for all configured games.")
                .blank()
                .text("This will:")
                .bullet("Backup local saves if they're newer")
                .bullet("Restore from snapshots if they're newer")
                .bullet("Skip games that are already up-to-date")
                .blank()
                .subtext("Games without installations will be skipped.")
                .build(),
            GameMenuEntry::AddMenuToSteam => PreviewBuilder::new()
                .header(NerdFont::Steam, "Add Menu to Steam")
                .text("Add the game menu as a non-Steam shortcut.")
                .blank()
                .text("Launches ins game menu in a terminal emulator")
                .text("directly from your Steam library.")
                .blank()
                .subtext("Steam must not be running when adding shortcuts.")
                .build(),
            GameMenuEntry::AddMenuToDesktop => PreviewBuilder::new()
                .header(NerdFont::Desktop, "Add Menu to Desktop")
                .text("Create a desktop shortcut for the game menu.")
                .blank()
                .text("Launches ins game menu in a terminal emulator")
                .text("directly from your desktop.")
                .blank()
                .subtext("The shortcut will be placed on your Desktop if possible,")
                .subtext("otherwise in the applications menu.")
                .build(),
            GameMenuEntry::CloseMenu => PreviewBuilder::new()
                .header(NerdFont::Cross, "Close Menu")
                .text("Close the game menu.")
                .blank()
                .text("This will exit the interactive game menu")
                .text("and return to the command prompt.")
                .build(),
        }
    }
}

pub(crate) fn render_game_preview(name: &str) -> String {
    match (InstantGameConfig::load(), InstallationsConfig::load()) {
        (Ok(game_config), Ok(installations)) => {
            let game = game_config.games.iter().find(|game| game.name.0 == name);
            let installation = installations
                .installations
                .iter()
                .find(|installation| installation.game_name.0 == name);

            match game {
                Some(game) => game.generate_preview_text(
                    &game.description,
                    &game.launch_command,
                    installation,
                ),
                None => format!("Game: {name}"),
            }
        }
        _ => format!("Game: {name}"),
    }
}

impl FzfSelectable for Game {
    fn fzf_display_text(&self) -> String {
        self.name.0.clone()
    }

    fn fzf_key(&self) -> String {
        self.name.0.clone()
    }

    fn fzf_preview(&self) -> FzfPreview {
        // Try to load installation data for more detailed preview
        match (
            InstallationsConfig::load(),
            &self.description,
            &self.launch_command,
        ) {
            (Ok(installations), description, launch_command) => {
                let installation = installations
                    .installations
                    .iter()
                    .find(|inst| inst.game_name.0 == self.name.0);

                let preview_text =
                    self.generate_preview_text(description, launch_command, installation);
                FzfPreview::Text(preview_text)
            }
            (Err(_), description, launch_command) => {
                // Fallback to basic info if installations config can't be loaded
                let mut preview = String::new();

                if let Some(desc) = description {
                    preview.push_str(&format!(" {}\n\n", desc));
                }

                if let Some(command) = launch_command {
                    preview.push_str(&format!(" Launch: {}\n", command));
                }

                if preview.is_empty() {
                    preview.push_str("No additional information available.");
                }

                FzfPreview::Text(preview)
            }
        }
    }
}

impl Game {
    fn generate_preview_text(
        &self,
        description: &Option<String>,
        launch_command: &Option<crate::game::launch_command::LaunchCommand>,
        installation: Option<&crate::game::config::GameInstallation>,
    ) -> String {
        use crate::ui::catppuccin::colors;
        use crate::ui::preview::PreviewBuilder;

        let mut builder = PreviewBuilder::new()
            .header(NerdFont::Gamepad, &self.name.0)
            .blank();

        // Description
        if let Some(desc) = description {
            builder = builder.text(desc).blank();
        }

        // Launch command
        if let Some(command) = launch_command {
            builder = builder.field("Launch", &command.to_string());
        }

        if let Some(group) = &self.save_group {
            let binding = InstallationsConfig::load().ok().and_then(|local| {
                local
                    .save_groups
                    .into_iter()
                    .find(|binding| &binding.id == group)
            });
            builder = builder.field("Shared saves", group);
            builder = match binding {
                Some(binding) => builder
                    .field("Save path", &binding.saves.save_path.display_string())
                    .text("Restoring rolls back the whole shared group."),
                None => builder
                    .text("Backups not configured: shared saves are not bound on this device."),
            };
            return builder.build_string();
        }
        // Installation section
        if let Some(install) = installation.and_then(|entry| entry.saves.as_ref()) {
            let path_display = install.save_path.display_string();

            builder = builder
                .blank()
                .separator()
                .blank()
                .line(colors::GREEN, Some(NerdFont::Desktop), "This Device")
                .blank()
                .field_indented("Save Path", &path_display);

            // Save directory stats
            match get_save_directory_info(install.save_path.as_path()) {
                Ok(info) if info.file_count > 0 => {
                    builder = builder
                        .field_indented(
                            "Last Modified",
                            &format_system_time_for_display(info.last_modified),
                        )
                        .field_indented("Files", &info.file_count.to_string())
                        .field_indented("Size", &format_file_size(info.total_size));
                }
                Ok(_) => {
                    builder = builder.field_indented("Local Saves", "No save files found");
                }
                Err(_) => {
                    builder = builder.field_indented("Local Saves", "Unable to analyze");
                }
            }

            // Checkpoint
            if let Some(checkpoint) = &install.nearest_checkpoint {
                builder = builder.field_indented("Checkpoint", checkpoint);
            }

            // Dependencies
        } else {
            builder = builder
                .blank()
                .separator()
                .blank()
                .line(
                    colors::YELLOW,
                    Some(NerdFont::Warning),
                    "Backups not configured",
                )
                .blank()
                .text("Saves on this device are not backed up or restored.")
                .blank()
                .text("Launch the game once if its save files don't exist yet.")
                .text("Then choose \"Set up saves\" from its menu. You'll")
                .text("be prompted to:")
                .bullet("Locate the game's save data directory")
                .bullet("Optionally restore from existing backups");
        }

        // Game dependencies (from config)
        if !self.dependencies.is_empty() {
            builder = builder.blank().separator().blank().line(
                colors::MAUVE,
                Some(NerdFont::Package),
                &format!("Dependencies ({})", self.dependencies.len()),
            );

            for dep in self.dependencies.iter().take(3) {
                builder = builder.bullet(&format!("{} ({})", dep.id, kind_label(dep.source_type)));
            }

            if self.dependencies.len() > 3 {
                builder = builder.subtext(&format!("  … and {} more", self.dependencies.len() - 3));
            }
        }

        builder.build_string()
    }
}

/// Helper function to get human-readable label for PathContentKind
fn kind_label(kind: PathContentKind) -> &'static str {
    match kind {
        PathContentKind::Directory => "Directory",
        PathContentKind::File => "File",
    }
}

/// Helper function to select a game interactively
/// Returns Some(game_name) if a game was selected, None if cancelled
pub fn select_game_interactive(prompt_message: Option<&str>) -> Result<Option<String>> {
    let config = InstantGameConfig::load().context("Failed to load game configuration")?;

    if config.games.is_empty() {
        println!("No games configured yet.");
        println!("Use '{} game add' to add a game.", env!("CARGO_BIN_NAME"));
        return Ok(None);
    }

    // Show FZF menu to select game
    if let Some(message) = prompt_message {
        FzfWrapper::message(message).context("Failed to show selection prompt")?;
    }

    let result = FzfWrapper::builder()
        .responsive_layout()
        .items(config.games.clone())
        .select_one()
        .map_err(|e| anyhow::anyhow!("Failed to select game: {}", e))?;

    let selected = match result {
        crate::menu_utils::DialogOutcome::Submitted(game) => Some(game),
        crate::menu_utils::DialogOutcome::Cancelled => None,
    };

    match selected {
        Some(game) => Ok(Some(game.name.0)),
        None => {
            println!("No game selected.");
            Ok(None)
        }
    }
}

/// Rows of the game menu: the fixed actions, then the games in `sort` order.
///
/// `score` reports how recently and often a game was launched; it is only
/// consulted for [`GameSort::Smart`].
pub(crate) fn menu_entries(
    config: &InstantGameConfig,
    installations: &InstallationsConfig,
    sort: GameSort,
    score: impl Fn(&str) -> f64,
) -> Vec<GameMenuEntry> {
    let mut entries = vec![
        GameMenuEntry::AddGame,
        GameMenuEntry::SetupGames,
        GameMenuEntry::SyncAll,
        GameMenuEntry::AddMenuToSteam,
        GameMenuEntry::AddMenuToDesktop,
        GameMenuEntry::CloseMenu,
    ];

    // Add all games with installation status
    let games = config
        .games
        .iter()
        .map(|game| {
            let is_installed = config
                .resolve_owner(installations, &config.owner_id(&game.name.0))
                .is_ok();
            GameMenuEntry::Game(game.name.0.clone(), is_installed)
        })
        .collect();
    entries.extend(sort_games(games, sort, score));
    entries
}

/// Select a game menu entry (game or special action)
/// Returns Some(entry) if selected, None if cancelled.
///
/// Pressing the sort key chooses a new order for the games and reopens the
/// menu with the entry that was focused still under the cursor.
pub fn select_game_menu_entry(
    cursor: &mut MenuCursor,
    sort: &mut GameSort,
) -> Result<Option<GameMenuEntry>> {
    let config = InstantGameConfig::load().context("Failed to load game configuration")?;
    let installations =
        InstallationsConfig::load().context("Failed to load installations configuration")?;
    let history = LaunchHistory::load();
    let keybinds = [sort_keybind()?.with_gamepad(GamepadButton::West)];

    loop {
        let entries = menu_entries(&config, &installations, *sort, |name| history.score(name));

        let mut builder = FzfWrapper::builder()
            .header(
                HeaderBuilder::new(NerdFont::Gamepad, "Game Menu")
                    .field("Sort", sort.label())
                    .build(),
            )
            .prompt("Select")
            .responsive_layout();

        if let Some(index) = cursor.initial_index(&entries) {
            builder = builder.initial_index(index);
        }

        // Show menu
        let result = builder
            .items(entries.clone())
            .keybinds(&keybinds)
            .select()
            .map_err(|e| anyhow::anyhow!("Failed to select from game menu: {}", e))?;

        match result {
            DialogOutcome::Submitted(selection) => {
                let Some(item) = selection.items.into_iter().next() else {
                    continue;
                };
                // Reordering the games must not move the cursor off the
                // entry the user was on.
                cursor.update(&item, &entries);
                if selection.action == Some(SortRequested) {
                    if let Some(chosen) = choose_sort(*sort)? {
                        *sort = chosen;
                    }
                    continue;
                }
                return Ok(Some(item));
            }
            DialogOutcome::Cancelled => return Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::dot::test_util::EnvGuard;
    use crate::game::config::GameInstallation;
    use crate::game::frecency::record_launch;
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};

    /// Two games whose config order matches neither the alphabetical nor the
    /// installed order. Only Alpha has save backups on this device.
    struct Fixture {
        _temp: tempfile::TempDir,
        _config_home: EnvGuard,
        _cache_home: EnvGuard,
    }

    fn fixture() -> Result<Fixture> {
        let temp = tempfile::tempdir()?;
        let config_home = EnvGuard::set("XDG_CONFIG_HOME", temp.path().join("config"));
        let cache_home = EnvGuard::set("XDG_CACHE_HOME", temp.path().join("cache"));
        InstantGameConfig {
            games: vec![Game::new("Zeta"), Game::new("Alpha")],
            ..Default::default()
        }
        .save()?;
        InstallationsConfig {
            installations: vec![GameInstallation::with_kind(
                "Alpha",
                TildePath::new(temp.path().to_path_buf()),
                PathContentKind::Directory,
            )],
            ..Default::default()
        }
        .save()?;
        Ok(Fixture {
            _temp: temp,
            _config_home: config_home,
            _cache_home: cache_home,
        })
    }

    fn current_entries(sort: GameSort) -> Result<Vec<GameMenuEntry>> {
        Ok(menu_entries(
            &InstantGameConfig::load()?,
            &InstallationsConfig::load()?,
            sort,
            |name| LaunchHistory::load().score(name),
        ))
    }

    fn game_names(entries: &[GameMenuEntry]) -> Vec<&str> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                GameMenuEntry::Game(name, _) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    #[serial_test::serial]
    fn menu_keeps_its_actions_above_the_games() -> Result<()> {
        let _fixture = fixture()?;

        let entries = current_entries(GameSort::Alphabetical)?;

        assert_eq!(entries.len(), 8);
        assert!(matches!(entries[0], GameMenuEntry::AddGame));
        assert!(matches!(entries[5], GameMenuEntry::CloseMenu));
        assert_eq!(game_names(&entries), ["Alpha", "Zeta"]);
        assert_eq!(
            entries[6],
            GameMenuEntry::Game("Alpha".into(), true),
            "installation status is kept for the installed order"
        );
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn games_default_to_smart_ranking() -> Result<()> {
        let _fixture = fixture()?;
        record_launch("Zeta");

        assert_eq!(
            game_names(&current_entries(GameSort::default())?),
            ["Zeta", "Alpha"]
        );
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn sort_key_reorders_games_and_keeps_the_focused_game() -> Result<()> {
        let _fixture = fixture()?;
        record_launch("Zeta");
        let mut cursor = MenuCursor::new();
        let mut sort = GameSort::default();
        // Rows: six actions, then Zeta (played) and Alpha. Zeta is focused
        // when the sort key is pressed; Alphabetical is the fourth row of the
        // sort chooser, after Back.
        let _mock = MockQueue::new()
            .keybind_action("ctrl-s", vec![6])
            .select_index(3)
            .select_index(6)
            .guard();

        let entry = select_game_menu_entry(&mut cursor, &mut sort)?;

        assert_eq!(entry, Some(GameMenuEntry::Game("Alpha".into(), true)));
        assert_eq!(sort, GameSort::Alphabetical);
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn focused_game_follows_the_new_order() -> Result<()> {
        let _fixture = fixture()?;
        record_launch("Zeta");
        let mut cursor = MenuCursor::new();
        let mut sort = GameSort::default();
        // Installed is the third row of the sort chooser, after Back. It puts
        // Alpha first, so Zeta moves from row 6 to row 7.
        let _mock = MockQueue::new()
            .keybind_action("ctrl-s", vec![6])
            .select_index(2)
            .cancel_selection()
            .guard();

        assert_eq!(select_game_menu_entry(&mut cursor, &mut sort)?, None);

        assert_eq!(sort, GameSort::Installed);
        let entries = current_entries(sort)?;
        assert_eq!(game_names(&entries), ["Alpha", "Zeta"]);
        assert_eq!(cursor.initial_index(&entries), Some(7));
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn dismissing_the_sort_chooser_keeps_the_order() -> Result<()> {
        let _fixture = fixture()?;
        record_launch("Zeta");
        let mut cursor = MenuCursor::new();
        let mut sort = GameSort::default();
        let _mock = MockQueue::new()
            .keybind_action("ctrl-s", vec![6])
            .cancel_selection()
            .select_index(6)
            .guard();

        let entry = select_game_menu_entry(&mut cursor, &mut sort)?;

        assert_eq!(entry, Some(GameMenuEntry::Game("Zeta".into(), false)));
        assert_eq!(sort, GameSort::Smart);
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }
}
