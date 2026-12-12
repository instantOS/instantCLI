//! Azahar (3DS emulator) game save auto-discovery
//!
//! Scans Azahar's SDMC directories to discover title IDs that have
//! existing save data, then correlates them with ROM files
//! found in Azahar's recent file list and game directories.
//!
//! Azahar (Citra fork) stores saves in:
//! `sdmc/Nintendo 3DS/<ID0>/<ID1>/title/<high>/<title_id_low>/data/`
//!
//! Supports both Flatpak and native installations.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::DiscoveredGame;
use super::utils::{display_name_from_path, parse_game_directories, parse_recent_files};
use crate::common::TildePath;
use crate::menu::protocol::FzfPreview;
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

/// Native Azahar data directory
const NATIVE_DATA_DIR: &str = "~/.local/share/azahar-emu";

/// Native Azahar config directory
const NATIVE_CONFIG_DIR: &str = "~/.config/azahar-emu";

/// Flatpak Azahar data directory
const FLATPAK_DATA_DIR: &str = "~/.var/app/org.azahar_emu.Azahar/data/azahar-emu";

/// Flatpak Azahar config directory
const FLATPAK_CONFIG_DIR: &str = "~/.var/app/org.azahar_emu.Azahar/config/azahar-emu";

/// SDMC subpath (relative to data dir)
const SDMC_SUBPATH: &str = "sdmc/Nintendo 3DS";

#[derive(Debug, Clone)]
pub struct AzaharDiscoveredGame {
    pub display_name: String,
    pub title_id: String,
    pub game_path: Option<PathBuf>,
    pub save_path: PathBuf,
    pub install_type: AzaharInstallType,
    pub is_existing: bool,
    pub tracked_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AzaharInstallType {
    Flatpak,
    Native,
}

impl std::fmt::Display for AzaharInstallType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AzaharInstallType::Flatpak => write!(f, "Flatpak"),
            AzaharInstallType::Native => write!(f, "Native"),
        }
    }
}

impl AzaharDiscoveredGame {
    pub fn new(
        display_name: String,
        title_id: String,
        game_path: Option<PathBuf>,
        save_path: PathBuf,
        install_type: AzaharInstallType,
    ) -> Self {
        Self {
            display_name,
            title_id,
            game_path,
            save_path,
            install_type,
            is_existing: false,
            tracked_name: None,
        }
    }
}

impl DiscoveredGame for AzaharDiscoveredGame {
    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn save_path(&self) -> Option<&PathBuf> {
        Some(&self.save_path)
    }

    fn game_path(&self) -> Option<&PathBuf> {
        self.game_path.as_ref()
    }

    fn title_id(&self) -> Option<&str> {
        Some(&self.title_id)
    }

    fn launch_hint(&self) -> Option<super::DiscoveryLaunchHint> {
        Some(super::DiscoveryLaunchHint::Emulator {
            platform: crate::game::launch_command::EmulatorPlatform::Azahar,
            source: match self.install_type {
                AzaharInstallType::Native => super::EmulatorSaveSource::Native,
                AzaharInstallType::Flatpak => super::EmulatorSaveSource::Flatpak,
            },
            game: self.game_path.clone(),
        })
    }

    fn platform_name(&self) -> &'static str {
        "Nintendo 3DS"
    }

    fn platform_short(&self) -> &'static str {
        "3DS"
    }

    fn unique_key(&self) -> String {
        format!(
            "azahar:{}:{}|{}",
            self.install_type,
            self.title_id,
            self.save_path.to_string_lossy()
        )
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
        let header_name = self.tracked_name.as_deref().unwrap_or(&self.display_name);

        let mut builder = PreviewBuilder::new()
            .header(
                if self.is_existing {
                    NerdFont::Check
                } else {
                    NerdFont::Gamepad
                },
                header_name,
            )
            .text(&format!("Platform: {}", self.platform_name()))
            .text(&format!("Title ID: {}", self.title_id))
            .text(&format!("Source: {}", self.install_type))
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

        if self.is_existing {
            builder = builder.subtext("Already tracked · press Enter to open game menu");
        } else {
            builder = builder.subtext("Auto-discovered from Azahar emulator");
        }

        builder.build()
    }

    fn clone_box(&self) -> Box<dyn DiscoveredGame> {
        Box::new(self.clone())
    }
}

/// Check if Azahar is installed (either Flatpak or native)
pub fn is_azahar_installed() -> bool {
    is_native_installed() || is_flatpak_installed()
}

/// Check if native Azahar is installed
fn is_native_installed() -> bool {
    TildePath::from_str(NATIVE_DATA_DIR).is_dir()
}

/// Check if Azahar Flatpak is installed
fn is_flatpak_installed() -> bool {
    TildePath::from_str(FLATPAK_DATA_DIR).is_dir()
}

/// Discover Azahar games that have existing save data.
///
/// 1. Scans the SDMC directory structure for title IDs.
/// 2. Collects ROM files from Azahar's recent files and game directories.
/// 3. Uses the program ID in each ROM header to match it to saves.
/// 4. Returns one entry per save path, sorted by display name.
pub fn discover_azahar_games() -> Result<Vec<AzaharDiscoveredGame>> {
    if !is_azahar_installed() {
        return Ok(Vec::new());
    }

    let mut results: Vec<AzaharDiscoveredGame> = Vec::new();

    if is_native_installed() {
        let native_data = PathBuf::from(shellexpand::tilde(NATIVE_DATA_DIR).into_owned());
        let native_config = PathBuf::from(shellexpand::tilde(NATIVE_CONFIG_DIR).into_owned());
        results.extend(discover_from_installation(
            &native_data,
            &native_config,
            AzaharInstallType::Native,
        )?);
    }

    if is_flatpak_installed() {
        let flatpak_data = PathBuf::from(shellexpand::tilde(FLATPAK_DATA_DIR).into_owned());
        let flatpak_config = PathBuf::from(shellexpand::tilde(FLATPAK_CONFIG_DIR).into_owned());
        results.extend(discover_from_installation(
            &flatpak_data,
            &flatpak_config,
            AzaharInstallType::Flatpak,
        )?);
    }

    results.sort_by_cached_key(|game| (game.display_name.to_lowercase(), game.unique_key()));

    Ok(results)
}

/// Discover games from a specific installation (native or flatpak)
fn discover_from_installation(
    data_dir: &Path,
    config_dir: &Path,
    install_type: AzaharInstallType,
) -> Result<Vec<AzaharDiscoveredGame>> {
    let save_dirs = find_save_directories(data_dir);
    if save_dirs.is_empty() {
        return Ok(Vec::new());
    }

    let (recent_roms, game_dirs) = collect_rom_sources(config_dir);
    let rom_index = build_rom_index(&recent_roms, &game_dirs);

    let results: Vec<AzaharDiscoveredGame> = save_dirs
        .into_iter()
        .map(|(title_id, save_path)| {
            let (display_name, game_path) = match rom_index.get(&title_id) {
                Some(rom_path) => {
                    let name = display_name_from_path(rom_path);
                    (name, Some(rom_path.clone()))
                }
                None => (title_id.clone(), None),
            };

            AzaharDiscoveredGame::new(display_name, title_id, game_path, save_path, install_type)
        })
        .collect();

    Ok(results)
}

/// Keep every save path, including the same title under different SDMC profiles.
fn find_save_directories(data_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut saves = Vec::new();

    let sdmc_base = data_dir.join(SDMC_SUBPATH);
    if !sdmc_base.is_dir() {
        return saves;
    }

    let id0_entries = match fs::read_dir(&sdmc_base) {
        Ok(entries) => entries,
        Err(_) => return saves,
    };

    for id0_entry in id0_entries.flatten() {
        let id0_path = id0_entry.path();
        if !id0_path.is_dir() {
            continue;
        }

        let id1_entries = match fs::read_dir(&id0_path) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for id1_entry in id1_entries.flatten() {
            let id1_path = id1_entry.path();
            if !id1_path.is_dir() {
                continue;
            }

            let title_base = id1_path.join("title");
            if !title_base.is_dir() {
                continue;
            }

            scan_title_directories(&title_base, &mut saves);
        }
    }

    saves
}

/// Scan title directories for save data.
fn scan_title_directories(title_base: &Path, saves: &mut Vec<(String, PathBuf)>) {
    let high_entries = match fs::read_dir(title_base) {
        Ok(entries) => entries,
        Err(_) => return,
    };

    for high_entry in high_entries.flatten() {
        let high_path = high_entry.path();
        if !high_path.is_dir() {
            continue;
        }

        let low_entries = match fs::read_dir(&high_path) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for low_entry in low_entries.flatten() {
            let low_path = low_entry.path();
            if !low_path.is_dir() {
                continue;
            }

            let data_path = low_path.join("data");
            if data_path.is_dir()
                && let (Some(high), Some(low)) = (
                    high_path.file_name().and_then(|n| n.to_str()),
                    low_path.file_name().and_then(|n| n.to_str()),
                )
                && let Some(title_id) = build_title_id(high, low)
            {
                saves.push((title_id, data_path));
            }
        }
    }
}

/// Build a title ID from high and low directory names.
/// High: 8 hex chars, Low: 8 hex chars → Title ID: 16 hex chars
fn build_title_id(high: &str, low: &str) -> Option<String> {
    if high.len() == 8 && low.len() == 8 && is_hex_string(high) && is_hex_string(low) {
        Some(format!("{}{}", high.to_uppercase(), low.to_uppercase()))
    } else {
        None
    }
}

fn is_hex_string(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Collect ROM sources from Azahar's config.
/// Returns (recent_roms, game_directories).
fn collect_rom_sources(config_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let qt_config_path = config_dir.join("qt-config.ini");
    let config_content = match fs::read_to_string(&qt_config_path) {
        Ok(content) => content,
        Err(_) => return (Vec::new(), Vec::new()),
    };

    let recent = parse_recent_files(&config_content)
        .into_iter()
        .filter(|path| path.is_file() && is_azahar_game_file(path))
        .collect();
    let dirs = parse_game_directories(&config_content, &["INSTALLED", "SYSTEM"]);

    (recent, dirs)
}

/// Check if a file has a valid 3DS game extension
fn is_azahar_game_file(path: &Path) -> bool {
    crate::game::platforms::validation::has_valid_extension(
        path,
        crate::game::launch_command::EmulatorPlatform::Azahar.extensions(),
    )
}

/// Prefer a recently opened copy when several images have the same program ID.
fn build_rom_index(recent_roms: &[PathBuf], game_dirs: &[PathBuf]) -> HashMap<String, PathBuf> {
    let mut library_roms: Vec<_> = game_dirs
        .iter()
        .flat_map(|dir| fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| is_azahar_game_file(path) && path.is_file())
        .collect();
    library_roms.sort();
    library_roms.dedup();

    let mut index = HashMap::new();
    for path in recent_roms.iter().chain(&library_roms) {
        if let Some(title_id) = read_program_id(path) {
            index
                .entry(format!("{title_id:016X}"))
                .or_insert_with(|| path.clone());
        }
    }
    index
}

/// NCCH contains the program ID. For an NCSD cartridge image, read it from
/// the first NCCH partition. These fields are in the unencrypted headers.
/// https://www.3dbrew.org/wiki/NCSD and https://www.3dbrew.org/wiki/NCCH
fn read_program_id(path: &Path) -> Option<u64> {
    const HEADER_SIZE: usize = 0x200;
    const MAGIC: std::ops::Range<usize> = 0x100..0x104;

    let mut file = File::open(path).ok()?;
    let mut header = [0; HEADER_SIZE];
    file.read_exact(&mut header).ok()?;
    if &header[MAGIC] == b"NCSD" {
        let start = u32::from_le_bytes(header[0x120..0x124].try_into().ok()?);
        let length = u32::from_le_bytes(header[0x124..0x128].try_into().ok()?);
        if start == 0 || length == 0 {
            return None;
        }
        file.seek(SeekFrom::Start(u64::from(start) * HEADER_SIZE as u64))
            .ok()?;
        file.read_exact(&mut header).ok()?;
    }
    if &header[MAGIC] != b"NCCH" {
        return None;
    }
    let id = u64::from_le_bytes(header[0x118..0x120].try_into().ok()?);
    (id != 0).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_save_by_rom_header_and_keeps_each_profile() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let data = root.join(SDMC_SUBPATH);
        for profile in ["profile-a", "profile-b"] {
            fs::create_dir_all(data.join(profile).join("user/title/00040000/00012300/data"))?;
        }
        fs::create_dir_all(data.join("profile-a/user/title/00040000/00045600/data"))?;

        // The cartridge's filename mentions the other title. The program ID
        // in the first partition is the one used in the save layout.
        let rom = root.join("Game 0004000000045600.3ds");
        let mut bytes = vec![0; 0x600];
        bytes[0x100..0x104].copy_from_slice(b"NCSD");
        bytes[0x120..0x124].copy_from_slice(&2_u32.to_le_bytes());
        bytes[0x124..0x128].copy_from_slice(&1_u32.to_le_bytes());
        bytes[0x500..0x504].copy_from_slice(b"NCCH");
        bytes[0x518..0x520].copy_from_slice(&0x0004000000012300_u64.to_le_bytes());
        fs::write(&rom, bytes)?;

        let unknown = root.join("Unknown.cxi");
        fs::write(&unknown, b"unrecognizable header")?;
        fs::write(
            root.join("qt-config.ini"),
            format!(
                "[Paths]\nrecentFiles={}, {}\n",
                rom.display(),
                unknown.display()
            ),
        )?;

        let games = discover_from_installation(root, root, AzaharInstallType::Native)?;
        assert_eq!(games.len(), 3);
        assert_eq!(
            games
                .iter()
                .filter(|game| game.game_path.as_ref() == Some(&rom))
                .count(),
            2
        );
        assert!(
            games
                .iter()
                .any(|game| game.display_name == "0004000000045600" && game.game_path.is_none())
        );
        Ok(())
    }

    #[test]
    fn build_title_id_valid() {
        assert_eq!(
            build_title_id("00040000", "00179800"),
            Some("0004000000179800".to_string())
        );
        assert_eq!(
            build_title_id("00040000", "ABCDEF00"),
            Some("00040000ABCDEF00".to_string())
        );
    }

    #[test]
    fn build_title_id_invalid() {
        assert_eq!(build_title_id("0004000", "00179800"), None);
        assert_eq!(build_title_id("00040000", "0017980"), None);
        assert_eq!(build_title_id("ZZZZZZZZ", "00179800"), None);
    }

    #[test]
    fn is_azahar_game_file_valid() {
        assert!(is_azahar_game_file(Path::new("game.3ds")));
        assert!(is_azahar_game_file(Path::new("game.3DS")));
        assert!(is_azahar_game_file(Path::new("game.cia")));
        assert!(is_azahar_game_file(Path::new("game.cxi")));
    }

    #[test]
    fn is_azahar_game_file_invalid() {
        assert!(!is_azahar_game_file(Path::new("game.iso")));
        assert!(!is_azahar_game_file(Path::new("game.nsp")));
    }
}
