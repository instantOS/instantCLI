//! Save discovery for Eden and Lichii. ROM association is best-effort and uses
//! title IDs in filenames. Saves without a matching ROM are still listed.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::utils::{display_name_from_path, parse_game_directories, parse_recent_files};
use super::{DiscoveredGame, DiscoveryLaunchHint, EmulatorSaveSource};
use crate::common::TildePath;
use crate::game::launch_command::EmulatorPlatform;
use crate::game::platforms::validation::has_valid_extension;
use crate::menu::protocol::FzfPreview;
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

const LEGACY_SAVE_DIRECTORY: &str = "0000000000000000";
const SPECIAL_GAMEDIRS: &[&str] = &["SDMC", "UserNAND", "SysNAND"];

#[derive(Debug, Clone)]
pub(super) struct SwitchDiscoveredGame {
    platform: EmulatorPlatform,
    display_name: String,
    title_id: String,
    game_path: Option<PathBuf>,
    save_path: PathBuf,
    tracked_name: Option<String>,
}

impl DiscoveredGame for SwitchDiscoveredGame {
    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn save_path(&self) -> Option<&PathBuf> {
        Some(&self.save_path)
    }

    fn game_path(&self) -> Option<&PathBuf> {
        self.game_path.as_ref()
    }

    fn launch_hint(&self) -> Option<DiscoveryLaunchHint> {
        Some(DiscoveryLaunchHint::Emulator {
            platform: self.platform,
            source: EmulatorSaveSource::Native,
            game: self.game_path.clone(),
        })
    }

    fn platform_name(&self) -> &'static str {
        self.platform.system_name()
    }

    fn platform_short(&self) -> &'static str {
        match self.platform {
            EmulatorPlatform::Lichii => "Lichii",
            _ => "Switch",
        }
    }

    fn unique_key(&self) -> String {
        format!(
            "{}:{}|{}",
            self.platform.id(),
            self.title_id,
            self.save_path.to_string_lossy()
        )
    }

    fn is_existing(&self) -> bool {
        self.tracked_name.is_some()
    }

    fn tracked_name(&self) -> Option<&str> {
        self.tracked_name.as_deref()
    }

    fn set_existing(&mut self, tracked_name: String) {
        self.tracked_name = Some(tracked_name);
    }

    fn build_preview(&self) -> FzfPreview {
        let save_display = TildePath::new(self.save_path.clone()).display_string();
        let header_name = self.tracked_name.as_deref().unwrap_or(&self.display_name);

        let mut builder = PreviewBuilder::new()
            .header(
                if self.is_existing() {
                    NerdFont::Check
                } else {
                    NerdFont::Gamepad
                },
                header_name,
            )
            .text(&format!("Platform: {}", self.platform_name()))
            .text(&format!("Title ID: {}", self.title_id))
            .blank()
            .separator()
            .blank();

        if let Some(ref game_file) = self.game_path {
            builder = builder
                .text("Game file:")
                .bullet(&game_file.to_string_lossy())
                .blank();
        }

        builder = builder
            .text("Save data:")
            .bullet(&save_display)
            .blank()
            .separator()
            .blank();

        if self.is_existing() {
            builder = builder.subtext("Already tracked — press Enter to open game menu");
        } else {
            builder = builder.subtext(&format!(
                "Auto-discovered from {} emulator",
                self.platform.name()
            ));
        }

        builder.build()
    }

    fn clone_box(&self) -> Box<dyn DiscoveredGame> {
        Box::new(self.clone())
    }
}

fn config_path(platform: EmulatorPlatform) -> Option<PathBuf> {
    match platform {
        EmulatorPlatform::Eden => Some(TildePath::from_str("~/.config/eden/qt-config.ini").into()),
        EmulatorPlatform::Lichii => Some(dirs::config_dir()?.join("lichii/qt-config.ini")),
        _ => None,
    }
}

fn save_base(platform: EmulatorPlatform, config: &str) -> Option<PathBuf> {
    let save_root = match platform {
        EmulatorPlatform::Eden => TildePath::from_str("~/.local/share/eden/nand").into(),
        EmulatorPlatform::Lichii => lichii_save_root(config)
            .or_else(|| dirs::data_dir().map(|dir| dir.join("lichii/nand")))?,
        _ => return None,
    };
    Some(save_root.join("user/save"))
}

fn lichii_save_root(config: &str) -> Option<PathBuf> {
    let mut in_storage = false;
    let mut nand = None;
    let mut saves = None;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_storage = matches!(line, "[Data%20Storage]" | "[Data Storage]");
        } else if in_storage && let Some((key, value)) = line.split_once('=') {
            let path = PathBuf::from(value.trim().trim_matches('"'));
            if !path.as_os_str().is_empty() {
                match key.trim() {
                    "save_directory" => saves = Some(path),
                    "nand_directory" => nand = Some(path),
                    _ => {}
                }
            }
        }
    }
    saves.or(nand).filter(|path| path.is_dir())
}

/// Recommend a launcher from the save path when adding a game manually.
pub(in crate::game::platforms) fn platform_for_save_path(path: &Path) -> Option<EmulatorPlatform> {
    if path
        .ancestors()
        .any(|ancestor| ancestor.ends_with(".local/share/eden/nand/user/save/0000000000000000"))
    {
        return Some(EmulatorPlatform::Eden);
    }

    let is_lichii_layout = |base: &Path| {
        path.strip_prefix(base).is_ok_and(|relative| {
            relative.starts_with(LEGACY_SAVE_DIRECTORY)
                || relative.starts_with("account")
                || relative.starts_with("device")
        })
    };
    if path
        .ancestors()
        .any(|ancestor| ancestor.ends_with("lichii/nand/user/save") && is_lichii_layout(ancestor))
    {
        return Some(EmulatorPlatform::Lichii);
    }

    let config = fs::read_to_string(config_path(EmulatorPlatform::Lichii)?).ok()?;
    lichii_save_root(&config)
        .is_some_and(|root| is_lichii_layout(&root.join("user/save")))
        .then_some(EmulatorPlatform::Lichii)
}

pub(super) fn discover(platform: EmulatorPlatform) -> Vec<SwitchDiscoveredGame> {
    let Some(config_path) = config_path(platform) else {
        return Vec::new();
    };
    let config = fs::read_to_string(config_path).unwrap_or_default();
    let Some(save_base) = save_base(platform, &config) else {
        return Vec::new();
    };
    discover_games(platform, &save_base, &config)
}

fn discover_games(
    platform: EmulatorPlatform,
    save_base: &Path,
    config: &str,
) -> Vec<SwitchDiscoveredGame> {
    let save_dirs = find_save_directories(platform, save_base);
    if save_dirs.is_empty() {
        return Vec::new();
    }

    let rom_files = collect_rom_files(platform, config);
    let rom_index = build_rom_index(&rom_files, &save_dirs);

    let mut results: Vec<_> = save_dirs
        .into_iter()
        .map(|(title_id, save_path)| {
            let game_path = rom_index.get(&title_id).cloned();
            let display_name = game_path
                .as_deref()
                .map(display_name_from_path)
                .unwrap_or_else(|| title_id.clone());
            SwitchDiscoveredGame {
                platform,
                display_name,
                title_id,
                game_path,
                save_path,
                tracked_name: None,
            }
        })
        .collect();
    results.sort_by_cached_key(|game| (game.display_name.to_lowercase(), game.title_id.clone()));
    results
}

fn child_directories(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
}

fn find_save_directories(platform: EmulatorPlatform, save_base: &Path) -> HashMap<String, PathBuf> {
    let mut saves = HashMap::new();

    let mut add_titles = |root: &Path, slot: Option<&str>| {
        for title in child_directories(root) {
            let Some(title_id) = title.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !is_valid_title_id(title_id) {
                continue;
            }
            let key = title_id.to_ascii_uppercase();
            let save = match slot {
                Some(slot) => title.join(slot),
                None => title,
            };
            if save.is_dir() {
                saves.entry(key).or_insert(save);
            }
        }
    };

    if platform == EmulatorPlatform::Lichii {
        // Lichii checks the newer account/device slot before the legacy path.
        for profile in child_directories(&save_base.join("account")) {
            add_titles(&profile, Some("0"));
        }
        add_titles(&save_base.join("device"), Some("0"));
    }
    for profile in child_directories(&save_base.join(LEGACY_SAVE_DIRECTORY)) {
        add_titles(&profile, None);
    }

    saves
}

/// Check whether a string looks like a valid 16-character hex title ID
fn is_valid_title_id(s: &str) -> bool {
    s.len() == 16 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn collect_rom_files(platform: EmulatorPlatform, config: &str) -> Vec<PathBuf> {
    let mut files = parse_recent_files(config);
    for dir in parse_game_directories(config, SPECIAL_GAMEDIRS) {
        if let Ok(entries) = fs::read_dir(dir) {
            files.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    files.retain(|path| path.is_file() && has_valid_extension(path, platform.extensions()));
    files
}

pub(in crate::game::platforms) fn collect_configured_rom_files(
    platform: EmulatorPlatform,
) -> Vec<PathBuf> {
    config_path(platform)
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|config| collect_rom_files(platform, &config))
        .unwrap_or_default()
}

/// Build an index mapping title IDs to ROM paths.
///
/// A ROM is associated with a title ID if its filename (case-insensitive)
/// contains the title ID string. This is a heuristic — filenames are not
/// required to follow any particular convention.
fn build_rom_index(
    rom_files: &[PathBuf],
    save_dirs: &HashMap<String, PathBuf>,
) -> HashMap<String, PathBuf> {
    let mut index: HashMap<String, PathBuf> = HashMap::new();

    for rom_path in rom_files {
        let file_name = match rom_path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_uppercase(),
            None => continue,
        };

        for title_id in save_dirs.keys() {
            if file_name.contains(title_id.as_str()) {
                index
                    .entry(title_id.clone())
                    .or_insert_with(|| rom_path.clone());
            }
        }
    }

    index
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // -- title ID validation --

    #[test]
    fn valid_title_id_16_hex() {
        assert!(is_valid_title_id("0123456789ABCDEF"));
        assert!(is_valid_title_id("abcdef0123456789"));
    }

    #[test]
    fn invalid_title_id_wrong_length() {
        assert!(!is_valid_title_id("0123456789ABCDE")); // 15 chars
        assert!(!is_valid_title_id("0123456789ABCDEF0")); // 17 chars
        assert!(!is_valid_title_id(""));
    }

    #[test]
    fn invalid_title_id_non_hex() {
        assert!(!is_valid_title_id("ZZZZZZZZZZZZZZZZ"));
        assert!(!is_valid_title_id("012345678_ABCDEF"));
    }

    #[test]
    fn parse_game_directories_skips_virtual_names() {
        let config = concat!(
            "Paths\\gamedirs\\1\\path=SDMC\n",
            "Paths\\gamedirs\\2\\path=UserNAND\n",
            "Paths\\gamedirs\\3\\path=SysNAND\n",
            "Paths\\gamedirs\\4\\path=/tmp\n",
        );
        let dirs = parse_game_directories(config, SPECIAL_GAMEDIRS);
        assert!(dirs.iter().all(|d| {
            let name = d.to_string_lossy();
            !SPECIAL_GAMEDIRS.contains(&name.as_ref())
        }));
    }

    // -- ROM ↔ title ID matching --

    #[test]
    fn rom_index_matches_title_id_in_filename() {
        let tid = "0123456789ABCDEF".to_string();
        let rom = PathBuf::from("/games/My Game [0123456789ABCDEF][v0].nsp");
        let mut saves = HashMap::new();
        saves.insert(
            tid.clone(),
            PathBuf::from("/saves/profile/0123456789ABCDEF"),
        );

        let index = build_rom_index(std::slice::from_ref(&rom), &saves);
        assert_eq!(index.get(&tid), Some(&rom));
    }

    #[test]
    fn rom_index_no_match_when_id_absent() {
        let tid = "0123456789ABCDEF".to_string();
        let rom = PathBuf::from("/games/some-game.nsp");
        let mut saves = HashMap::new();
        saves.insert(
            tid.clone(),
            PathBuf::from("/saves/profile/0123456789ABCDEF"),
        );

        let index = build_rom_index(&[rom], &saves);
        assert!(!index.contains_key(&tid));
    }
}
