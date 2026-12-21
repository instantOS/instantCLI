use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use crate::game::operations::GAME_MENU_SHORTCUT_NAME;
use crate::ui::nerd_font::NerdFont;

mod collections;
use collections::{INS_SHORTCUT_TAG, sync_ins_collection_best_effort};
pub use collections::{INS_STEAM_COLLECTION_NAME, reconcile_ins_collection};

#[derive(Debug, Clone)]
pub struct SteamShortcut {
    pub app_id: Option<u32>,
    pub app_name: String,
    pub exe: String,
    pub start_dir: String,
    pub icon: String,
    pub shortcut_path: String,
    pub launch_options: String,
    pub is_hidden: u32,
    pub allow_desktop_config: u32,
    pub allow_overlay: u32,
    pub openvr: u32,
    pub devkit: u32,
    pub devkit_game_id: String,
    pub last_play_time: u32,
    pub tags: Vec<String>,
}

impl SteamShortcut {
    fn new(app_name: &str, exe: &str, start_dir: &str, launch_options: &str) -> Self {
        Self {
            app_id: None,
            app_name: app_name.to_string(),
            exe: exe.to_string(),
            start_dir: start_dir.to_string(),
            icon: String::new(),
            shortcut_path: String::new(),
            launch_options: launch_options.to_string(),
            is_hidden: 0,
            allow_desktop_config: 1,
            allow_overlay: 1,
            openvr: 0,
            devkit: 0,
            devkit_game_id: String::new(),
            last_play_time: 0,
            tags: Vec::new(),
        }
    }

    pub fn compute_app_id(&self) -> u32 {
        compute_shortcut_app_id_from_values(&self.exe, &self.app_name)
    }

    /// Steam stores an explicit app ID for shortcuts once it has sanitized
    /// them. Prefer that value over the legacy CRC32 formula so prefix
    /// lookup keeps matching compatdata directories.
    pub fn effective_app_id(&self) -> u32 {
        self.app_id
            .filter(|app_id| *app_id != 0)
            .unwrap_or_else(|| self.compute_app_id())
    }
}

pub fn compute_shortcut_app_id_from_values(exe: &str, app_name: &str) -> u32 {
    let input = format!("{exe}{app_name}");
    crc32(input.as_bytes()) | 0x8000_0000
}

fn ins_shortcut_name(game_name: &str) -> String {
    format!("{game_name} (ins)")
}

fn matches_game_shortcut_name(app_name: &str, game_name: &str) -> bool {
    app_name == game_name || app_name == ins_shortcut_name(game_name)
}

pub fn list_steam_shortcuts() -> Result<Vec<SteamShortcut>> {
    let userdata_dirs = find_steam_userdata_dirs()?;
    let mut shortcuts = Vec::new();

    for userdata_dir in &userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);
        shortcuts.extend(read_shortcuts_vdf(&vdf_path).unwrap_or_default());
    }

    shortcuts.sort_by(|a, b| {
        a.app_name
            .cmp(&b.app_name)
            .then_with(|| a.exe.cmp(&b.exe))
            .then_with(|| a.start_dir.cmp(&b.start_dir))
    });
    shortcuts
        .dedup_by(|a, b| a.app_name == b.app_name && a.exe == b.exe && a.start_dir == b.start_dir);

    Ok(shortcuts)
}

fn find_steam_userdata_dirs() -> Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    let home = dirs::home_dir().ok_or_else(|| anyhow!("Cannot determine home directory"))?;

    let candidates = [
        home.join(".local/share/Steam/userdata"),
        home.join(".steam/steam/userdata"),
    ];

    for base in &candidates {
        if base.is_dir()
            && let Ok(entries) = std::fs::read_dir(base)
        {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir()
                    && let Some(name) = path.file_name().and_then(|n| n.to_str())
                    && name.chars().all(|c| c.is_ascii_digit())
                {
                    dirs.push(path);
                }
            }
        }
    }

    dirs.sort();
    dirs.dedup_by(|a, b| match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    });

    Ok(dirs)
}

fn shortcuts_vdf_path(userdata_dir: &Path) -> PathBuf {
    userdata_dir.join("config").join("shortcuts.vdf")
}

fn read_shortcuts_vdf(path: &Path) -> Result<Vec<SteamShortcut>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let data = std::fs::read(path).context("Failed to read shortcuts.vdf")?;
    parse_shortcuts_vdf(&data)
}

fn parse_shortcuts_vdf(data: &[u8]) -> Result<Vec<SteamShortcut>> {
    let mut pos = 0;
    let mut shortcuts = Vec::new();

    if data.is_empty() {
        return Ok(shortcuts);
    }

    if pos >= data.len() || data[pos] != 0x00 {
        return Ok(shortcuts);
    }
    pos += 1;

    let name_end = data[pos..]
        .iter()
        .position(|&b| b == 0x00)
        .ok_or_else(|| anyhow!("Invalid VDF: unterminated string"))?;
    pos += name_end + 1;

    loop {
        if pos >= data.len() || data[pos] == 0x08 {
            break;
        }

        if data[pos] != 0x00 {
            break;
        }
        pos += 1;

        let name_end = data[pos..]
            .iter()
            .position(|&b| b == 0x00)
            .ok_or_else(|| anyhow!("Invalid VDF: unterminated entry name"))?;
        pos += name_end + 1;

        let mut shortcut = SteamShortcut::new("", "", "", "");
        let mut tags = Vec::new();

        loop {
            if pos >= data.len() || data[pos] == 0x08 {
                pos += 1;
                break;
            }

            let field_type = data[pos];
            pos += 1;

            let name_end = data[pos..]
                .iter()
                .position(|&b| b == 0x00)
                .ok_or_else(|| anyhow!("Invalid VDF: unterminated field name"))?;
            let field_name = String::from_utf8_lossy(&data[pos..pos + name_end]).to_string();
            pos += name_end + 1;

            match field_type {
                0x01 => {
                    let val_end = data[pos..]
                        .iter()
                        .position(|&b| b == 0x00)
                        .ok_or_else(|| anyhow!("Invalid VDF: unterminated string value"))?;
                    let value = String::from_utf8_lossy(&data[pos..pos + val_end]).to_string();
                    pos += val_end + 1;

                    match field_name.to_lowercase().as_str() {
                        "appname" => shortcut.app_name = value,
                        "exe" => shortcut.exe = value,
                        "startdir" => shortcut.start_dir = value,
                        "icon" => shortcut.icon = value,
                        "shortcutpath" => shortcut.shortcut_path = value,
                        "launchoptions" => shortcut.launch_options = value,
                        "devkitgameid" => shortcut.devkit_game_id = value,
                        _ => {}
                    }
                }
                0x02 => {
                    if pos + 4 > data.len() {
                        bail!("Invalid VDF: truncated integer");
                    }
                    let value = u32::from_le_bytes([
                        data[pos],
                        data[pos + 1],
                        data[pos + 2],
                        data[pos + 3],
                    ]);
                    pos += 4;

                    match field_name.to_lowercase().as_str() {
                        "appid" => shortcut.app_id = (value != 0).then_some(value),
                        "ishidden" => shortcut.is_hidden = value,
                        "allowdesktopconfig" => shortcut.allow_desktop_config = value,
                        "allowoverlay" => shortcut.allow_overlay = value,
                        "openvr" => shortcut.openvr = value,
                        "devkit" => shortcut.devkit = value,
                        "lastplaytime" => shortcut.last_play_time = value,
                        _ => {}
                    }
                }
                0x00 => {
                    if field_name.to_lowercase() == "tags" {
                        loop {
                            if pos >= data.len() || data[pos] == 0x08 {
                                pos += 1;
                                break;
                            }
                            let tag_type = data[pos];
                            pos += 1;

                            let idx_end = data[pos..]
                                .iter()
                                .position(|&b| b == 0x00)
                                .ok_or_else(|| anyhow!("Invalid VDF: unterminated tag index"))?;
                            pos += idx_end + 1;

                            if tag_type == 0x01 {
                                let val_end =
                                    data[pos..].iter().position(|&b| b == 0x00).ok_or_else(
                                        || anyhow!("Invalid VDF: unterminated tag value"),
                                    )?;
                                let tag_val =
                                    String::from_utf8_lossy(&data[pos..pos + val_end]).to_string();
                                pos += val_end + 1;
                                tags.push(tag_val);
                            }
                        }
                    } else {
                        skip_map(data, &mut pos)?;
                    }
                }
                _ => {
                    break;
                }
            }
        }

        shortcut.tags = tags;
        shortcuts.push(shortcut);
    }

    Ok(shortcuts)
}

fn skip_map(data: &[u8], pos: &mut usize) -> Result<()> {
    loop {
        if *pos >= data.len() || data[*pos] == 0x08 {
            *pos += 1;
            break;
        }
        let field_type = data[*pos];
        *pos += 1;

        let name_end = data[*pos..]
            .iter()
            .position(|&b| b == 0x00)
            .ok_or_else(|| anyhow!("Invalid VDF: unterminated field name in skip"))?;
        *pos += name_end + 1;

        match field_type {
            0x01 => {
                let val_end = data[*pos..]
                    .iter()
                    .position(|&b| b == 0x00)
                    .ok_or_else(|| anyhow!("Invalid VDF: unterminated string in skip"))?;
                *pos += val_end + 1;
            }
            0x02 => {
                *pos += 4;
            }
            0x00 => {
                skip_map(data, pos)?;
            }
            _ => break,
        }
    }
    Ok(())
}

fn write_shortcuts_vdf(shortcuts: &[SteamShortcut]) -> Vec<u8> {
    let mut buf = Vec::new();

    buf.push(0x00);
    buf.extend_from_slice(b"shortcuts\0");

    for (i, shortcut) in shortcuts.iter().enumerate() {
        buf.push(0x00);
        buf.extend_from_slice(i.to_string().as_bytes());
        buf.push(0x00);

        write_vdf_int(&mut buf, "appid", shortcut.effective_app_id());
        write_vdf_string(&mut buf, "AppName", &shortcut.app_name);
        write_vdf_string(&mut buf, "exe", &shortcut.exe);
        write_vdf_string(&mut buf, "StartDir", &shortcut.start_dir);
        write_vdf_string(&mut buf, "icon", &shortcut.icon);
        write_vdf_string(&mut buf, "ShortcutPath", &shortcut.shortcut_path);
        write_vdf_string(&mut buf, "LaunchOptions", &shortcut.launch_options);

        write_vdf_int(&mut buf, "IsHidden", shortcut.is_hidden);
        write_vdf_int(
            &mut buf,
            "AllowDesktopConfig",
            shortcut.allow_desktop_config,
        );
        write_vdf_int(&mut buf, "AllowOverlay", shortcut.allow_overlay);
        write_vdf_int(&mut buf, "OpenVR", shortcut.openvr);
        write_vdf_int(&mut buf, "Devkit", shortcut.devkit);
        write_vdf_string(&mut buf, "DevkitGameID", &shortcut.devkit_game_id);
        write_vdf_int(&mut buf, "LastPlayTime", shortcut.last_play_time);

        buf.push(0x00);
        buf.extend_from_slice(b"tags\0");
        for (j, tag) in shortcut.tags.iter().enumerate() {
            write_vdf_string(&mut buf, &j.to_string(), tag);
        }
        buf.push(0x08);

        buf.push(0x08);
    }

    buf.push(0x08);
    buf.push(0x08);

    buf
}

fn write_vdf_string(buf: &mut Vec<u8>, name: &str, value: &str) {
    buf.push(0x01);
    buf.extend_from_slice(name.as_bytes());
    buf.push(0x00);
    buf.extend_from_slice(value.as_bytes());
    buf.push(0x00);
}

fn write_vdf_int(buf: &mut Vec<u8>, name: &str, value: u32) {
    buf.push(0x02);
    buf.extend_from_slice(name.as_bytes());
    buf.push(0x00);
    buf.extend_from_slice(&value.to_le_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn is_steam_running() -> bool {
    std::process::Command::new("pgrep")
        .arg("-x")
        .arg("steam")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Detect if running as an AppImage binary
fn is_appimage() -> bool {
    // Check APPIMAGE environment variable (set by AppImage runtime)
    if std::env::var("APPIMAGE").is_ok() {
        return true;
    }
    // Fallback: check if current exe path ends with .AppImage
    if let Ok(current_exe) = std::env::current_exe()
        && let Some(path_str) = current_exe.to_str()
    {
        return path_str.to_lowercase().ends_with(".appimage");
    }
    false
}

/// Build launch options for Steam shortcuts
/// On SteamOS in gaming mode, AppImages need --appimage-extract-and-run
/// because FUSE is not available in the sandboxed Steam Runtime
fn build_launch_options(game_name: &str) -> String {
    use crate::common::distro::OperatingSystem;

    let base_cmd = format!("game launch \"{}\"", game_name);

    // Check if running on SteamOS using the existing utility
    if is_appimage() && OperatingSystem::detect() == OperatingSystem::SteamOS {
        // SteamOS gaming mode doesn't have FUSE, so we need to extract and run
        format!("--appimage-extract-and-run {}", base_cmd)
    } else {
        base_cmd
    }
}

pub fn add_game_to_steam(game_name: &str, _launch_command: &str) -> Result<(bool, bool)> {
    let steam_running = is_steam_running();
    if steam_running {
        eprintln!(
            "Warning: Steam is currently running. Shortcuts added now will only appear after restarting Steam.\n\
             Steam may overwrite shortcuts.vdf when it exits.\n\
             The '{}' Steam collection will not be updated while Steam is running.",
            INS_STEAM_COLLECTION_NAME
        );
    }

    let userdata_dirs = find_steam_userdata_dirs()?;
    if userdata_dirs.is_empty() {
        bail!(
            "No Steam userdata directories found.\n\
             Is Steam installed?"
        );
    }

    let ins_bin = crate::common::shell::resolve_current_binary();
    let ins_bin_str = ins_bin.to_string_lossy().to_string();

    let exe = format!("\"{}\"", ins_bin_str);
    let start_dir = format!(
        "\"{}\"",
        ins_bin
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    );
    let launch_options = build_launch_options(game_name);
    let app_name = ins_shortcut_name(game_name);

    let mut added_count = 0;

    for userdata_dir in &userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);

        if let Some(parent) = vdf_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }

        let mut shortcuts = read_shortcuts_vdf(&vdf_path).unwrap_or_default();

        let already_exists = shortcuts
            .iter()
            .any(|s| matches_game_shortcut_name(&s.app_name, game_name));
        if !already_exists {
            let mut shortcut = SteamShortcut::new(&app_name, &exe, &start_dir, &launch_options);
            shortcut.tags = vec![INS_SHORTCUT_TAG.to_string()];
            shortcuts.push(shortcut);

            let data = write_shortcuts_vdf(&shortcuts);

            if vdf_path.exists() {
                let backup_path = vdf_path.with_extension("vdf.bak");
                std::fs::copy(&vdf_path, &backup_path).context("Failed to backup shortcuts.vdf")?;
            }

            std::fs::write(&vdf_path, data).context("Failed to write shortcuts.vdf")?;

            added_count += 1;
        }

        sync_ins_collection_best_effort(userdata_dir, &shortcuts, steam_running);
    }

    Ok((added_count > 0, steam_running))
}

pub fn is_game_in_steam(game_name: &str) -> Result<bool> {
    let userdata_dirs = match find_steam_userdata_dirs() {
        Ok(dirs) => dirs,
        Err(_) => return Ok(false),
    };

    if userdata_dirs.is_empty() {
        return Ok(false);
    }

    for userdata_dir in &userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);
        let shortcuts = read_shortcuts_vdf(&vdf_path).unwrap_or_default();
        if shortcuts
            .iter()
            .any(|s| matches_game_shortcut_name(&s.app_name, game_name))
        {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Get shortcut details for a game if it exists in Steam
pub fn get_game_shortcut(game_name: &str) -> Result<Option<SteamShortcut>> {
    let userdata_dirs = find_steam_userdata_dirs()?;

    for userdata_dir in &userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);
        let shortcuts = read_shortcuts_vdf(&vdf_path).unwrap_or_default();
        if let Some(shortcut) = shortcuts
            .iter()
            .find(|s| matches_game_shortcut_name(&s.app_name, game_name))
            .cloned()
        {
            return Ok(Some(shortcut));
        }
    }

    Ok(None)
}

/// Build a user-friendly warning message when Steam is running during shortcut modifications
pub fn format_steam_running_warning(operation: &str) -> String {
    format!(
        "{} Steam is currently running.\n\
         The shortcut has been {operation}, but changes will only take effect after restarting Steam.\n\
         Note: If Steam exits before you restart, the changes may be lost.\n\
         The '{}' Steam collection is only updated while Steam is closed.",
        char::from(NerdFont::Warning),
        INS_STEAM_COLLECTION_NAME
    )
}

pub fn remove_game_from_steam(game_name: &str) -> Result<(bool, bool)> {
    let steam_running = is_steam_running();
    if steam_running {
        eprintln!(
            "Warning: Steam is currently running. Shortcuts removed now will only be removed after restarting Steam.\n\
             Steam may overwrite shortcuts.vdf when it exits.\n\
             The '{}' Steam collection will not be updated while Steam is running.",
            INS_STEAM_COLLECTION_NAME
        );
    }

    let userdata_dirs = find_steam_userdata_dirs()?;
    if userdata_dirs.is_empty() {
        bail!("No Steam userdata directories found.");
    }

    let mut removed_count = 0;

    for userdata_dir in &userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);
        if !vdf_path.exists() {
            continue;
        }

        let mut shortcuts = read_shortcuts_vdf(&vdf_path).unwrap_or_default();
        let initial_len = shortcuts.len();

        shortcuts.retain(|s| !matches_game_shortcut_name(&s.app_name, game_name));

        if shortcuts.len() < initial_len {
            let data = write_shortcuts_vdf(&shortcuts);

            if vdf_path.exists() {
                let backup_path = vdf_path.with_extension("vdf.bak");
                std::fs::copy(&vdf_path, &backup_path).context("Failed to backup shortcuts.vdf")?;
            }

            std::fs::write(&vdf_path, data).context("Failed to write shortcuts.vdf")?;
            removed_count += 1;
        }

        sync_ins_collection_best_effort(userdata_dir, &shortcuts, steam_running);
    }

    Ok((removed_count > 0, steam_running))
}

pub fn add_game_menu_to_steam() -> Result<(bool, bool)> {
    let steam_running = is_steam_running();
    if steam_running {
        eprintln!(
            "Warning: Steam is currently running. Shortcuts added now will only appear after restarting Steam.\n\
             Steam may overwrite shortcuts.vdf when it exits.\n\
             The '{}' Steam collection will not be updated while Steam is running.",
            INS_STEAM_COLLECTION_NAME
        );
    }

    let userdata_dirs = find_steam_userdata_dirs()?;
    if userdata_dirs.is_empty() {
        bail!(
            "No Steam userdata directories found.\n\
             Is Steam installed?"
        );
    }

    let ins_bin = crate::common::shell::resolve_current_binary();
    let ins_bin_str = ins_bin.to_string_lossy().to_string();

    let exe = format!("\"{}\"", ins_bin_str);
    let start_dir = format!(
        "\"{}\"",
        ins_bin
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    );

    // Build launch options for the game menu shortcut
    // On SteamOS with AppImage, we need --appimage-extract-and-run
    use crate::common::distro::OperatingSystem;
    let launch_options = if is_appimage() && OperatingSystem::detect() == OperatingSystem::SteamOS {
        "--appimage-extract-and-run game menu --gui".to_string()
    } else {
        "game menu --gui".to_string()
    };

    let app_name = GAME_MENU_SHORTCUT_NAME;

    let mut added_count = 0;

    for userdata_dir in &userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);

        if let Some(parent) = vdf_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }

        let mut shortcuts = read_shortcuts_vdf(&vdf_path).unwrap_or_default();

        let already_exists = shortcuts
            .iter()
            .any(|s| matches_game_shortcut_name(&s.app_name, app_name));
        if !already_exists {
            let mut shortcut = SteamShortcut::new(app_name, &exe, &start_dir, &launch_options);
            shortcut.tags = vec![INS_SHORTCUT_TAG.to_string()];
            shortcuts.push(shortcut);

            let data = write_shortcuts_vdf(&shortcuts);

            if vdf_path.exists() {
                let backup_path = vdf_path.with_extension("vdf.bak");
                std::fs::copy(&vdf_path, &backup_path).context("Failed to backup shortcuts.vdf")?;
            }

            std::fs::write(&vdf_path, data).context("Failed to write shortcuts.vdf")?;

            added_count += 1;
        }

        sync_ins_collection_best_effort(userdata_dir, &shortcuts, steam_running);
    }

    Ok((added_count > 0, steam_running))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty() {
        let data = write_shortcuts_vdf(&[]);
        let parsed = parse_shortcuts_vdf(&data).unwrap();
        assert!(parsed.is_empty());
    }

    #[test]
    fn roundtrip_single_shortcut() {
        let mut shortcut =
            SteamShortcut::new("TestGame", "\"/usr/bin/test\"", "\"/usr/bin\"", "--foo");
        shortcut.tags = vec!["tag1".to_string(), "tag2".to_string()];
        shortcut.is_hidden = 1;
        shortcut.allow_overlay = 0;

        let data = write_shortcuts_vdf(&[shortcut]);
        let parsed = parse_shortcuts_vdf(&data).unwrap();

        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].app_name, "TestGame");
        assert_eq!(parsed[0].exe, "\"/usr/bin/test\"");
        assert_eq!(parsed[0].start_dir, "\"/usr/bin\"");
        assert_eq!(parsed[0].launch_options, "--foo");
        assert_eq!(parsed[0].is_hidden, 1);
        assert_eq!(parsed[0].allow_overlay, 0);
        assert_eq!(parsed[0].allow_desktop_config, 1);
        assert_eq!(parsed[0].tags, vec!["tag1", "tag2"]);
        assert_eq!(parsed[0].app_id, Some(parsed[0].compute_app_id()));
    }

    #[test]
    fn roundtrip_preserves_explicit_shortcut_app_id() {
        let mut shortcut =
            SteamShortcut::new("Guacamelee! 2", "\"/games/Game64.exe\"", "/games", "");
        shortcut.app_id = Some(3_109_391_012);

        let data = write_shortcuts_vdf(&[shortcut.clone()]);
        let parsed = parse_shortcuts_vdf(&data).unwrap();

        assert_eq!(parsed[0].app_id, Some(3_109_391_012));
        assert_eq!(parsed[0].effective_app_id(), 3_109_391_012);
        assert_ne!(parsed[0].effective_app_id(), shortcut.compute_app_id());
    }

    #[test]
    fn roundtrip_multiple_shortcuts() {
        let shortcuts = vec![
            SteamShortcut::new("Game1", "/bin/g1", "/home", ""),
            SteamShortcut::new("Game2", "/bin/g2", "/home", "--opt"),
        ];

        let data = write_shortcuts_vdf(&shortcuts);
        let parsed = parse_shortcuts_vdf(&data).unwrap();

        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].app_name, "Game1");
        assert_eq!(parsed[1].app_name, "Game2");
        assert_eq!(parsed[1].launch_options, "--opt");
    }

    #[test]
    fn parse_empty_data() {
        let parsed = parse_shortcuts_vdf(&[]).unwrap();
        assert!(parsed.is_empty());
    }

    #[test]
    fn read_nonexistent_file() {
        let path = Path::new("/tmp/instantcli-test-nonexistent-shortcuts.vdf");
        let result = read_shortcuts_vdf(path).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn shortcut_app_id_is_stable() {
        let app_id = compute_shortcut_app_id_from_values("\"/usr/bin/test\"", "TestGame");
        assert_eq!(app_id, 2_311_890_076);
    }

    #[test]
    fn ins_shortcut_name_is_suffixed() {
        assert_eq!(ins_shortcut_name("Halo"), "Halo (ins)");
    }

    #[test]
    fn matches_legacy_and_suffixed_shortcut_names() {
        assert!(matches_game_shortcut_name("Halo", "Halo"));
        assert!(matches_game_shortcut_name("Halo (ins)", "Halo"));
        assert!(!matches_game_shortcut_name("Halo Infinite", "Halo"));
    }
}
