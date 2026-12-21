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

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

use super::DiscoveredGame;
use super::steam::collect_steam_library_roots;
use crate::common::TildePath;
use crate::game::operations::steam::{SteamShortcut, list_steam_shortcuts};
use crate::game::platforms::ludusavi::{
    DiscoveredWineSave, collect_matching_prefix_saves, collect_primary_wine_prefix_saves,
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
    possible_save_title: Option<String>,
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
            possible_save_title: None,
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

    fn possible_save_title(&self) -> Option<&str> {
        self.possible_save_title.as_deref()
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

fn prefixes_for_app(libraries: &[PathBuf], app_id: u32) -> Vec<PathBuf> {
    libraries
        .iter()
        .map(|library| {
            library
                .join("steamapps/compatdata")
                .join(app_id.to_string())
                .join("pfx")
        })
        .filter(|prefix| prefix.join("drive_c").is_dir())
        .collect()
}

fn shortcut_matches_game(shortcut: &SteamShortcut, game: &LegendaryInstalled) -> bool {
    let launch = &shortcut.launch_options;
    if !game.app_name.is_empty()
        && launch
            .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '='))
            .any(|part| part == game.app_name)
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

fn game_prefixes(
    game: &LegendaryInstalled,
    libraries: &[PathBuf],
    shortcuts: &[SteamShortcut],
    junk_store_prefix_ids: &HashMap<String, u32>,
) -> Vec<PathBuf> {
    if let Some(prefix) = find_wine_prefix(&game.install_path) {
        return vec![prefix];
    }
    if let Some(app_id) = junk_store_prefix_ids.get(&game.app_name) {
        let prefixes = prefixes_for_app(libraries, *app_id);
        if !prefixes.is_empty() {
            return prefixes;
        }
    }
    let mut prefixes: Vec<_> = shortcuts
        .iter()
        .filter(|shortcut| shortcut_matches_game(shortcut, game))
        .flat_map(|shortcut| prefixes_for_app(libraries, shortcut.effective_app_id()))
        .collect();
    prefixes.sort();
    prefixes.dedup();
    prefixes
}

fn normalized(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

fn names_match(left: &str, right: &str) -> bool {
    let (a, b) = (normalized(left), normalized(right));
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

fn compatdata_prefixes(libraries: &[PathBuf]) -> Vec<PathBuf> {
    let mut prefixes = Vec::new();
    for library in libraries {
        let path = library.join("steamapps/compatdata");
        let Ok(entries) = std::fs::read_dir(path) else {
            continue;
        };
        for entry in entries.flatten() {
            let prefix = entry.path().join("pfx");
            if prefix.join("drive_c").is_dir() {
                prefixes.push(prefix);
            }
        }
    }
    prefixes.sort();
    prefixes.dedup();
    prefixes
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

    let mut mapped = HashSet::new();
    let mut games = Vec::new();
    let mut unresolved = Vec::new();
    for game in &valid_games {
        let prefixes = game_prefixes(game, &libraries, &shortcuts, &junk_store_prefix_ids);
        if prefixes.is_empty() {
            unresolved.push(game);
        } else {
            mapped.extend(prefixes.iter().cloned());
        }
        games.push((game, prefixes));
    }

    // Shared, directly mapped prefixes may also contain unrelated Epic saves.
    let mut prefixes: Vec<_> = mapped.iter().cloned().collect();
    prefixes.sort();
    let mut scans = crate::common::parallel::map_ordered(&prefixes, |prefix| {
        (prefix.clone(), collect_primary_wine_prefix_saves(prefix))
    });

    if !unresolved.is_empty() {
        let mut fallback = compatdata_prefixes(&libraries);
        fallback.retain(|prefix| !mapped.contains(prefix));
        if !fallback.is_empty() {
            match collect_matching_prefix_saves(&fallback, |name| {
                unresolved.iter().any(|game| names_match(name, &game.title))
            }) {
                Ok(found) => scans.extend(found),
                Err(error) => {
                    log::warn!(target: "epic", "Could not scan fallback prefixes: {error:#}")
                }
            }
        }
    }
    emit_candidates(&games, &scans, &mut on_game)
}

/// Prefer exact titles. Keep every plausible prefix for the interactive picker.
fn emit_candidates(
    games: &[(&LegendaryInstalled, Vec<PathBuf>)],
    scans: &[(PathBuf, Vec<DiscoveredWineSave>)],
    mut on_game: impl FnMut(EpicDiscoveredGame) -> Result<()>,
) -> Result<()> {
    let mut matched = HashSet::new();
    for (game, prefixes) in games {
        let title = normalized(&game.title);
        let mut candidates = Vec::new();
        for (prefix, saves) in scans {
            if !prefixes.is_empty() && !prefixes.contains(prefix) {
                continue;
            }
            for save in saves {
                if names_match(&save.game_name, &game.title) {
                    candidates.push((prefix, save, normalized(&save.game_name) == title));
                }
            }
        }
        if candidates.iter().any(|(_, _, exact)| *exact) {
            candidates.retain(|(_, _, exact)| *exact);
        }
        let ambiguous = candidates.len() > 1;
        for (prefix, save, exact) in candidates {
            matched.insert(&save.save_path);
            let mut record = EpicDiscoveredGame::new(
                game.title.clone(),
                prefix.clone(),
                Some(game.app_name.clone()),
                Some(game.install_path.clone()),
                Some(game.executable.clone()),
                Some(game.launch_parameters.clone()),
                PathBuf::from(&save.save_path),
            );
            if ambiguous || !exact {
                record.possible_save_title = Some(save.game_name.clone());
            }
            on_game(record)?;
        }
    }
    // Only directly mapped prefixes can establish Epic ownership of other saves.
    for (prefix, saves) in scans {
        if !games.iter().any(|(_, prefixes)| prefixes.contains(prefix)) {
            continue;
        }
        for save in saves {
            if !matched.contains(&save.save_path) {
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

        let other = temp.path().join("OtherLibrary");
        let second_prefix = other.join("steamapps/compatdata/2682989042/pfx");
        std::fs::create_dir_all(second_prefix.join("drive_c")).unwrap();
        let found = game_prefixes(&game, &[library, other], &[], &ids);
        assert_eq!(found, vec![prefix, second_prefix]);
    }

    #[test]
    fn fallback_preserves_ambiguity_and_requires_confirmation_for_fuzzy_titles() -> Result<()> {
        let game = LegendaryInstalled {
            app_name: "hades".into(),
            title: "Hades".into(),
            install_path: "/games/Hades".into(),
            executable: "Hades.exe".into(),
            launch_parameters: String::new(),
        };
        let scan = |prefix: &str, title: &str| {
            (
                PathBuf::from(prefix),
                vec![DiscoveredWineSave::new(
                    title.into(),
                    format!("{prefix}/save"),
                    vec!["save".into()],
                    false,
                )],
            )
        };
        let scans = [
            scan("/sequel", "Hades II"),
            scan("/one", "Hades"),
            scan("/two", "HADES"),
        ];
        let discover = |count| -> Result<Vec<EpicDiscoveredGame>> {
            let mut rows = vec![];
            emit_candidates(&[(&game, vec![])], &scans[..count], |row| {
                rows.push(row);
                Ok(())
            })?;
            Ok(rows)
        };
        let fuzzy = discover(1)?;
        assert_eq!(fuzzy[0].possible_save_title(), Some("Hades II"));
        let exact = discover(2)?;
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].prefix_path, Path::new("/one"));
        assert_eq!(exact[0].possible_save_title(), None);
        let ambiguous = discover(3)?;
        assert_eq!(ambiguous.len(), 2);
        assert!(
            ambiguous
                .iter()
                .all(|row| row.possible_save_title().is_some())
        );
        assert_ne!(ambiguous[0].unique_key(), ambiguous[1].unique_key());
        Ok(())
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

        let games = [(&game, vec![prefix.clone()])];

        let scans = [(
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
        )];

        let mut discovered = Vec::new();
        emit_candidates(&games, &scans, |game| {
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
