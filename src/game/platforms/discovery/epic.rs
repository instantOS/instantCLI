//! Epic Games (via Legendary/Junkstore) game auto-discovery
//!
//! Scans `legendary list-installed --json` to discover installed Epic Games
//! titles. For each game, detects its Wine prefix and runs the Ludusavi
//! manifest scanner to find accurate save paths.
//!
//! Junkstore uses legendary under the hood, so this discovery method covers
//! both setups.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use walkdir::WalkDir;

use super::DiscoveredGame;
use super::steam::collect_steam_library_roots;
use crate::common::TildePath;
use crate::game::operations::steam::{SteamShortcut, list_steam_shortcuts};
use crate::game::platforms::ludusavi::{
    DiscoveredWineSave, WinePrefixScanOptions, choose_primary_save,
    collect_primary_wine_prefix_saves, collect_primary_wine_prefix_saves_with,
};
use crate::menu::protocol::FzfPreview;
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

/// A discovered Epic Games title with an accurate save path from Ludusavi
#[derive(Debug, Clone)]
pub struct EpicDiscoveredGame {
    pub display_name: String,
    pub prefix_path: PathBuf,
    pub app_name: Option<String>,
    pub install_path: Option<PathBuf>,
    pub executable: Option<String>,
    pub launch_parameters: Option<String>,
    pub save_path: PathBuf,
    pub is_existing: bool,
    pub tracked_name: Option<String>,
}

impl EpicDiscoveredGame {
    pub fn new(
        display_name: String,
        prefix_path: PathBuf,
        app_name: Option<String>,
        install_path: Option<PathBuf>,
        executable: Option<String>,
        launch_parameters: Option<String>,
        save_path: PathBuf,
    ) -> Self {
        Self {
            display_name,
            prefix_path,
            app_name,
            install_path,
            executable,
            launch_parameters,
            save_path,
            is_existing: false,
            tracked_name: None,
        }
    }

    /// Full path to the game executable
    pub fn exe_path(&self) -> PathBuf {
        self.install_path
            .as_ref()
            .zip(self.executable.as_ref())
            .map(|(install_path, executable)| install_path.join(executable))
            .unwrap_or_else(|| self.prefix_path.clone())
    }
}

impl DiscoveredGame for EpicDiscoveredGame {
    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn save_path(&self) -> Option<&PathBuf> {
        Some(&self.save_path)
    }

    fn game_path(&self) -> Option<&PathBuf> {
        self.install_path.as_ref()
    }

    fn prefix_path(&self) -> Option<&PathBuf> {
        Some(&self.prefix_path)
    }

    fn platform_name(&self) -> &'static str {
        "Epic Games"
    }

    fn platform_short(&self) -> &'static str {
        "Epic"
    }

    fn unique_key(&self) -> String {
        if let Some(app_name) = &self.app_name {
            format!("{app_name}|{}", self.save_path.to_string_lossy())
        } else {
            format!(
                "epic-prefix:{}|{}",
                self.prefix_path.to_string_lossy(),
                self.save_path.to_string_lossy()
            )
        }
    }

    fn is_existing(&self) -> bool {
        self.is_existing
    }

    fn tracked_name(&self) -> Option<&str> {
        self.tracked_name.as_deref()
    }

    fn set_existing(&mut self, tracked_name: String) {
        self.is_existing = true;
        self.tracked_name = Some(tracked_name);
    }

    fn build_preview(&self) -> FzfPreview {
        let save_display = TildePath::new(self.save_path.clone()).display_string();
        let prefix_display = TildePath::new(self.prefix_path.clone()).display_string();
        let header_name = self.tracked_name.as_deref().unwrap_or(&self.display_name);

        let mut builder = PreviewBuilder::new()
            .header(
                if self.is_existing {
                    NerdFont::Check
                } else {
                    NerdFont::Windows
                },
                header_name,
            )
            .text(&format!("Platform: {}", self.platform_name()));

        if let Some(app_name) = &self.app_name {
            builder = builder.text(&format!("App ID: {app_name}"));
        }

        builder = builder
            .blank()
            .separator()
            .blank()
            .text("Epic prefix:")
            .bullet(&prefix_display)
            .blank()
            .text("Save path:")
            .bullet(&save_display);

        if let Some(install_path) = &self.install_path {
            let install_display = TildePath::new(install_path.clone()).display_string();
            builder = builder
                .blank()
                .text("Install path:")
                .bullet(&install_display);
        }

        if self.install_path.is_some() && self.executable.is_some() {
            let exe_display = TildePath::new(self.exe_path()).display_string();
            builder = builder.blank().text("Executable:").bullet(&exe_display);
        }

        if let Some(launch_parameters) = &self.launch_parameters
            && !launch_parameters.is_empty()
        {
            builder = builder
                .blank()
                .text("Launch parameters:")
                .bullet(launch_parameters);
        }

        builder = builder.blank().separator().blank();

        if self.is_existing {
            builder = builder.subtext("Already tracked · press Enter to open game menu");
        } else {
            builder = builder.subtext("Auto-discovered from Epic Games (Legendary/Junkstore)");
        }

        builder.build()
    }

    fn clone_box(&self) -> Box<dyn DiscoveredGame> {
        Box::new(self.clone())
    }
}

#[derive(Debug, Deserialize)]
struct LegendaryInstalled {
    app_name: String,
    install_path: PathBuf,
    title: String,
    executable: String,
    #[serde(default)]
    launch_parameters: String,
}

/// Try running legendary (native first, then flatpak) and return JSON output
fn run_legendary_list_installed() -> Option<String> {
    if let Ok(output) = Command::new("legendary")
        .args(["list-installed", "--json"])
        .output()
        && output.status.success()
    {
        return Some(String::from_utf8_lossy(&output.stdout).into_owned());
    }

    if let Ok(output) = Command::new("flatpak")
        .args([
            "run",
            "com.github.derrod.legendary",
            "list-installed",
            "--json",
        ])
        .output()
        && output.status.success()
    {
        return Some(String::from_utf8_lossy(&output.stdout).into_owned());
    }

    None
}

/// Find the wine prefix root for a given path inside a prefix.
/// Walks up the directory tree looking for a `drive_c` directory.
fn find_wine_prefix(path: &Path) -> Option<PathBuf> {
    let mut current = path;
    loop {
        if current.join("drive_c").exists() {
            return Some(current.to_path_buf());
        }
        {
            let parent = current.parent()?;
            current = parent
        }
    }
}

fn load_junk_store_prefix_ids() -> HashMap<String, u32> {
    let Some(home) = dirs::home_dir() else {
        return HashMap::new();
    };
    load_junk_store_prefix_ids_from(&home.join("homebrew/data/Junk-Store/epic.db"))
}

fn load_junk_store_prefix_ids_from(path: &Path) -> HashMap<String, u32> {
    let mut ids = HashMap::new();
    if !path.is_file() {
        return ids;
    }
    let Ok(connection) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return ids;
    };
    let Ok(mut statement) = connection.prepare(
        "SELECT ShortName, SteamClientID FROM Game \
         WHERE SteamClientID IS NOT NULL AND SteamClientID != ''",
    ) else {
        return ids;
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
        ))
    }) else {
        return ids;
    };
    for (short_name, client_id) in rows.flatten() {
        let (Some(short_name), Some(client_id)) = (short_name, client_id) else {
            continue;
        };
        if let Ok(app_id) = client_id.trim().parse::<u32>() {
            ids.insert(short_name, app_id);
        }
    }
    ids
}

fn compatdata_prefix(libraries: &[PathBuf], app_id: u32) -> Option<PathBuf> {
    for library in libraries {
        let prefix = library
            .join("steamapps")
            .join("compatdata")
            .join(app_id.to_string())
            .join("pfx");
        if prefix.join("drive_c").is_dir() {
            return Some(prefix);
        }
    }
    None
}

fn shortcut_matches_game(shortcut: &SteamShortcut, game: &LegendaryInstalled) -> bool {
    let launch = &shortcut.launch_options;
    if launch.contains(&game.app_name)
        && (launch.contains("epic-launcher")
            || launch.contains("Junk-Store")
            || launch.contains("legendary"))
    {
        return true;
    }

    let shortcut_exe = shortcut.exe.trim().trim_matches('"');
    let expected_exe = game.install_path.join(&game.executable);
    !shortcut_exe.is_empty() && Path::new(shortcut_exe) == expected_exe
}

fn shortcut_prefix(
    game: &LegendaryInstalled,
    libraries: &[PathBuf],
    shortcuts: &[SteamShortcut],
) -> Option<PathBuf> {
    for shortcut in shortcuts {
        if !shortcut_matches_game(shortcut, game) {
            continue;
        }
        let explicit = shortcut.effective_app_id();
        let computed = shortcut.compute_app_id();
        for app_id in [explicit, computed] {
            if let Some(prefix) = compatdata_prefix(libraries, app_id) {
                return Some(prefix);
            }
        }
    }
    None
}

fn latest_modified(path: &Path) -> SystemTime {
    let mut latest = std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .unwrap_or(UNIX_EPOCH);
    if path.is_dir() {
        for entry in WalkDir::new(path)
            .into_iter()
            .filter_map(|entry| entry.ok())
        {
            if let Some(modified) = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok())
            {
                latest = latest.max(modified);
            }
        }
    }
    latest
}

/// Last-resort mapping for launchers that keep prefixes in Steam compatdata
/// but do not record the shortcut app ID in a place we can read.
fn prefix_by_save_match(libraries: &[PathBuf], game: &LegendaryInstalled) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for library in libraries {
        let compatdata = library.join("steamapps").join("compatdata");
        for entry in std::fs::read_dir(&compatdata)
            .into_iter()
            .flatten()
            .flatten()
        {
            let prefix = entry.path().join("pfx");
            if !prefix.join("drive_c").is_dir() {
                continue;
            }
            let matches_title = |name: &str| names_match(name, &game.title);
            let options = WinePrefixScanOptions::new(&prefix).with_name_filter(&matches_title);
            if let Some(save) = choose_primary_save(collect_primary_wine_prefix_saves_with(options))
            {
                candidates.push((latest_modified(Path::new(&save.save_path)), prefix));
            }
        }
    }
    candidates.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    candidates.into_iter().next().map(|(_, prefix)| prefix)
}

fn find_game_prefix(
    game: &LegendaryInstalled,
    libraries: &[PathBuf],
    shortcuts: &[SteamShortcut],
    junk_store_prefix_ids: &HashMap<String, u32>,
) -> Option<PathBuf> {
    if let Some(prefix) = find_wine_prefix(&game.install_path) {
        return Some(prefix);
    }
    if let Some(app_id) = junk_store_prefix_ids.get(&game.app_name)
        && let Some(prefix) = compatdata_prefix(libraries, *app_id)
    {
        return Some(prefix);
    }
    if let Some(prefix) = shortcut_prefix(game, libraries, shortcuts) {
        return Some(prefix);
    }
    prefix_by_save_match(libraries, game)
}

/// Check if a Ludusavi game name matches an Epic game title.
/// Uses case-insensitive matching with normalization so compact launcher
/// titles like `RollerCoasterTycoon3` still match manifest names.
fn names_match(ludusavi_name: &str, epic_title: &str) -> bool {
    let ludusavi_lower = ludusavi_name.to_lowercase();
    let epic_lower = epic_title.to_lowercase();

    // Direct substring match either way
    if ludusavi_lower.contains(&epic_lower) || epic_lower.contains(&ludusavi_lower) {
        return true;
    }

    let normalize = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };

    let ludusavi_norm = normalize(ludusavi_name);
    let epic_norm = normalize(epic_title);

    ludusavi_norm.contains(&epic_norm) || epic_norm.contains(&ludusavi_norm)
}

pub fn stream_discover_epic_games<F>(mut on_game: F) -> Result<()>
where
    F: FnMut(EpicDiscoveredGame) -> Result<()>,
{
    let json_output = match run_legendary_list_installed() {
        Some(output) => output,
        None => return Ok(()),
    };

    let games: Vec<LegendaryInstalled> = match serde_json::from_str(&json_output) {
        Ok(g) => g,
        Err(e) => {
            log::warn!(target: "epic", "Failed to parse legendary JSON: {e}");
            return Ok(());
        }
    };

    let valid_games: Vec<_> = games
        .into_iter()
        .filter(|g| g.install_path.exists())
        .collect();

    let libraries = collect_steam_library_roots().unwrap_or_default();
    let shortcuts = list_steam_shortcuts().unwrap_or_default();
    let junk_store_prefix_ids = load_junk_store_prefix_ids();

    let mut prefix_to_games: HashMap<PathBuf, Vec<&LegendaryInstalled>> = HashMap::new();
    for game in &valid_games {
        if let Some(prefix) = find_game_prefix(game, &libraries, &shortcuts, &junk_store_prefix_ids)
        {
            prefix_to_games.entry(prefix).or_default().push(game);
        }
    }

    // Prefixes are independent; scan them in parallel and keep a stable order.
    let mut prefixes: Vec<PathBuf> = prefix_to_games.keys().cloned().collect();
    prefixes.sort();
    let scanned = crate::common::parallel::map_ordered(&prefixes, |prefix| {
        (prefix.clone(), collect_primary_wine_prefix_saves(prefix))
    });
    let prefix_saves: HashMap<PathBuf, Vec<DiscoveredWineSave>> = scanned.into_iter().collect();

    stream_discover_epic_games_into(prefix_to_games, prefix_saves, &mut on_game)
}

fn stream_discover_epic_games_into<F>(
    prefix_to_games: HashMap<PathBuf, Vec<&LegendaryInstalled>>,
    prefix_saves: HashMap<PathBuf, Vec<DiscoveredWineSave>>,
    mut on_game: F,
) -> Result<()>
where
    F: FnMut(EpicDiscoveredGame) -> Result<()>,
{
    for (prefix, games) in prefix_to_games {
        let Some(saves) = prefix_saves.get(&prefix) else {
            continue;
        };

        let mut matched_app_names = HashSet::new();

        for save in saves {
            let matched_game = games.iter().find(|game| {
                !matched_app_names.contains(&game.app_name)
                    && names_match(&save.game_name, &game.title)
            });

            if let Some(game) = matched_game {
                matched_app_names.insert(game.app_name.clone());
                on_game(EpicDiscoveredGame::new(
                    game.title.clone(),
                    prefix.clone(),
                    Some(game.app_name.clone()),
                    Some(game.install_path.clone()),
                    Some(game.executable.clone()),
                    Some(game.launch_parameters.clone()),
                    PathBuf::from(&save.save_path),
                ))?;
            } else {
                on_game(EpicDiscoveredGame::new(
                    save.game_name.clone(),
                    prefix.clone(),
                    None,
                    None,
                    None,
                    None,
                    PathBuf::from(&save.save_path),
                ))?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_legendary_json_output() {
        let json = r#"[{
            "app_name": "9b48cbb1a0cf4a73b87ccbf4cde04b26",
            "install_path": "/home/deck/Games/epic/Sable",
            "title": "Sable",
            "version": "4.3.10-R.130",
            "executable": "Sable.exe",
            "launch_parameters": "",
            "platform": "Windows"
        }]"#;

        let games: Vec<LegendaryInstalled> = serde_json::from_str(json).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Sable");
        assert_eq!(games[0].app_name, "9b48cbb1a0cf4a73b87ccbf4cde04b26");
        assert_eq!(games[0].executable, "Sable.exe");
        assert_eq!(
            games[0].install_path,
            PathBuf::from("/home/deck/Games/epic/Sable")
        );
    }

    #[test]
    fn parse_with_launch_parameters() {
        let json = r#"[{
            "app_name": "639c5116ad7d4f31856c34aacda45f2d",
            "install_path": "/run/media/SK512/Games/epic/StyxMasterofShadowshWzSS",
            "title": "Styx: Master of Shadows",
            "executable": "Binaries/Win64/StyxGame.exe",
            "launch_parameters": "-SaveToUserDir"
        }]"#;

        let games: Vec<LegendaryInstalled> = serde_json::from_str(json).unwrap();
        assert_eq!(games[0].launch_parameters, "-SaveToUserDir");
    }

    #[test]
    fn parse_missing_optional_fields() {
        let json = r#"[{
            "app_name": "test123",
            "install_path": "/games/Test",
            "title": "Test Game",
            "executable": "Test.exe"
        }]"#;

        let games: Vec<LegendaryInstalled> = serde_json::from_str(json).unwrap();
        assert_eq!(games[0].launch_parameters, "");
    }

    #[test]
    fn names_match_direct() {
        assert!(names_match("Cyberpunk 2077", "Cyberpunk 2077"));
        assert!(names_match("The Witcher 3", "The Witcher 3: Wild Hunt"));
        assert!(names_match("Hades", "Hades"));
    }

    #[test]
    fn names_match_case_insensitive() {
        assert!(names_match("cyberpunk 2077", "CYBERPUNK 2077"));
        assert!(names_match("HADES", "hades"));
    }

    #[test]
    fn names_match_collapses_spacing_and_punctuation() {
        assert!(names_match(
            "RollerCoaster Tycoon 3",
            "RollerCoasterTycoon3"
        ));
        assert!(names_match(
            "The Witcher 3: Wild Hunt",
            "TheWitcher3WildHunt"
        ));
    }

    #[test]
    fn names_match_no_match() {
        assert!(!names_match("Cyberpunk 2077", "The Witcher 3"));
        assert!(!names_match("Hades", "Hollow Knight"));
    }

    #[test]
    fn find_wine_prefix_from_deep_path() {
        let temp = tempfile::tempdir().unwrap();
        let prefix = temp.path().join("prefix");
        let drive_c = prefix.join("drive_c");
        let game_dir = drive_c
            .join("Program Files")
            .join("Epic Games")
            .join("Game");
        std::fs::create_dir_all(&game_dir).unwrap();

        let found = find_wine_prefix(&game_dir);
        assert_eq!(found, Some(prefix));
    }

    #[test]
    fn find_wine_prefix_returns_none_for_non_prefix() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("native-game");
        std::fs::create_dir_all(&game_dir).unwrap();

        let prefix = find_wine_prefix(&game_dir);
        assert!(prefix.is_none());
    }

    #[test]
    fn loads_junk_store_short_name_prefix_ids() {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("epic.db");
        let connection = Connection::open(&db_path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE Game (ShortName TEXT, SteamClientID TEXT);\
                 INSERT INTO Game VALUES ('guacamelee-app', '2682989042');\
                 INSERT INTO Game VALUES ('missing-id', '');",
            )
            .unwrap();
        drop(connection);

        let ids = load_junk_store_prefix_ids_from(&db_path);

        assert_eq!(ids.get("guacamelee-app"), Some(&2_682_989_042));
        assert!(!ids.contains_key("missing-id"));
    }

    #[test]
    fn resolves_install_outside_prefix_via_junk_store_db() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("SteamLibrary");
        let prefix = library.join("steamapps/compatdata/2682989042/pfx");
        std::fs::create_dir_all(prefix.join("drive_c")).unwrap();

        let install_path = temp.path().join("Games/epic/Guacamelee2");
        std::fs::create_dir_all(&install_path).unwrap();
        let game = LegendaryInstalled {
            app_name: "guacamelee-app".to_string(),
            install_path,
            title: "Guacamelee! 2".to_string(),
            executable: "Game64.exe".to_string(),
            launch_parameters: String::new(),
        };
        let ids = HashMap::from([("guacamelee-app".to_string(), 2_682_989_042)]);

        let found = find_game_prefix(&game, &[library], &[], &ids);

        assert_eq!(found, Some(prefix));
    }

    #[test]
    fn emits_unmatched_saves_in_epic_prefix_without_install_metadata() {
        let prefix = PathBuf::from("/prefix");
        let install_path = PathBuf::from("/prefix/drive_c/Program Files/Sable");
        let game = LegendaryInstalled {
            app_name: "sable-app".to_string(),
            install_path: install_path.clone(),
            title: "Sable".to_string(),
            executable: "Sable.exe".to_string(),
            launch_parameters: String::new(),
        };

        let mut prefix_to_games = HashMap::new();
        prefix_to_games.insert(prefix.clone(), vec![&game]);

        let mut prefix_saves = HashMap::new();
        prefix_saves.insert(
            prefix.clone(),
            vec![
                DiscoveredWineSave::new(
                    "Sable".to_string(),
                    "/prefix/drive_c/users/test/Documents/Sable".to_string(),
                    vec!["save".to_string()],
                    false,
                ),
                DiscoveredWineSave::new(
                    "Bonus Epic Save".to_string(),
                    "/prefix/drive_c/users/test/Documents/Bonus Epic Save".to_string(),
                    vec!["save".to_string()],
                    false,
                ),
            ],
        );

        let mut discovered = Vec::new();
        stream_discover_epic_games_into(prefix_to_games, prefix_saves, |game| {
            discovered.push(game);
            Ok(())
        })
        .unwrap();

        assert_eq!(discovered.len(), 2);

        let sable = discovered
            .iter()
            .find(|game| game.display_name == "Sable")
            .unwrap();
        assert_eq!(sable.app_name.as_deref(), Some("sable-app"));
        assert_eq!(sable.install_path.as_ref(), Some(&install_path));

        let unmatched = discovered
            .iter()
            .find(|game| game.display_name == "Bonus Epic Save")
            .unwrap();
        assert!(unmatched.app_name.is_none());
        assert!(unmatched.install_path.is_none());
        assert_eq!(
            unmatched.save_path,
            PathBuf::from("/prefix/drive_c/users/test/Documents/Bonus Epic Save")
        );
    }
}
