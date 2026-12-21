use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::game::operations::GAME_MENU_SHORTCUT_NAME;
use crate::ui::nerd_font::NerdFont;

pub const INS_SHORTCUT_TAG: &str = "ins-game";
pub const INS_STEAM_COLLECTION_NAME: &str = "ins";
const INS_STEAM_COLLECTION_ID: &str = "ins-games";
const INS_COLLECTION_KEY_PREFIX: &str = "user-collections.";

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

fn cloudstorage_dir(userdata_dir: &Path) -> PathBuf {
    userdata_dir.join("config").join("cloudstorage")
}

fn collection_key() -> String {
    format!("{INS_COLLECTION_KEY_PREFIX}{INS_STEAM_COLLECTION_ID}")
}

fn is_ins_managed_shortcut(shortcut: &SteamShortcut) -> bool {
    shortcut.tags.iter().any(|tag| tag == INS_SHORTCUT_TAG)
        || shortcut.app_name == GAME_MENU_SHORTCUT_NAME
        || (shortcut.app_name.ends_with(" (ins)")
            && (shortcut.launch_options.contains("game launch")
                || shortcut.launch_options.contains("game menu")))
}

fn ins_collection_app_ids(shortcuts: &[SteamShortcut]) -> Vec<u32> {
    shortcuts
        .iter()
        .filter(|shortcut| is_ins_managed_shortcut(shortcut))
        .map(SteamShortcut::effective_app_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn json_namespace_id(value: &Value) -> Option<String> {
    match value {
        Value::Number(number) => number.as_u64().map(|id| id.to_string()),
        Value::String(text) if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) => {
            Some(text.clone())
        }
        _ => None,
    }
}

fn collection_namespace_path(cloud_dir: &Path) -> Option<PathBuf> {
    if !cloud_dir.is_dir() {
        return None;
    }

    let namespaces_path = cloud_dir.join("cloud-storage-namespaces.json");
    if let Ok(text) = std::fs::read_to_string(&namespaces_path)
        && let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&text)
    {
        for entry in entries {
            let Some(id) = entry
                .as_array()
                .and_then(|parts| parts.first())
                .and_then(json_namespace_id)
            else {
                continue;
            };
            let candidate = cloud_dir.join(format!("cloud-storage-namespace-{id}.json"));
            if let Ok(content) = std::fs::read_to_string(&candidate)
                && content.contains("\"user-collections.")
            {
                return Some(candidate);
            }
        }
    }

    let default_path = cloud_dir.join("cloud-storage-namespace-1.json");
    if default_path.is_file() {
        return Some(default_path);
    }

    let mut candidates: Vec<PathBuf> = std::fs::read_dir(cloud_dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("cloud-storage-namespace-")
                        && name.ends_with(".json")
                        && !name.ends_with(".modified.json")
                })
        })
        .collect();
    candidates.sort();
    candidates.into_iter().find(|candidate| {
        std::fs::read_to_string(candidate)
            .is_ok_and(|content| content.contains("\"user-collections."))
    })
}

fn json_app_id(value: &Value) -> Option<u32> {
    if let Some(id) = value.as_u64() {
        return u32::try_from(id).ok();
    }
    value
        .as_i64()
        .and_then(|id| i32::try_from(id).ok())
        .map(|id| id as u32)
}

fn version_value(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

fn next_cloud_version(cloud_data: &[Value]) -> u64 {
    cloud_data
        .iter()
        .filter_map(|entry| {
            entry
                .as_array()
                .and_then(|parts| parts.get(1))
                .and_then(|meta| meta.get("version"))
                .and_then(version_value)
        })
        .max()
        .unwrap_or(0)
        + 1
}

fn now_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn update_cloud_ins_collection(cloud_data: &mut Vec<Value>, desired: &[u32]) -> Result<bool> {
    let key = collection_key();
    let existing_index = cloud_data.iter().position(|entry| {
        entry
            .as_array()
            .and_then(|parts| parts.first())
            .and_then(Value::as_str)
            == Some(key.as_str())
    });

    if desired.is_empty() {
        let Some(index) = existing_index else {
            return Ok(false);
        };
        let is_deleted = cloud_data[index]
            .as_array()
            .and_then(|parts| parts.get(1))
            .and_then(|meta| meta.get("is_deleted"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_deleted {
            return Ok(false);
        }
        let version = next_cloud_version(cloud_data);
        cloud_data[index] = json!([
            key.clone(),
            {
                "key": key,
                "timestamp": now_unix_seconds(),
                "is_deleted": true,
                "version": version.to_string(),
            }
        ]);
        return Ok(true);
    }

    if let Some(index) = existing_index
        && let Some(meta) = cloud_data[index].as_array().and_then(|parts| parts.get(1))
        && !meta
            .get("is_deleted")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        && let Some(existing_value) = meta
            .get("value")
            .and_then(Value::as_str)
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
    {
        let mut existing_ids: Vec<u32> = existing_value
            .get("added")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(json_app_id).collect())
            .unwrap_or_default();
        existing_ids.sort_unstable();
        existing_ids.dedup();
        let existing_removed = existing_value
            .get("removed")
            .and_then(Value::as_array)
            .is_some_and(|items| items.is_empty());
        if existing_value.get("id").and_then(Value::as_str) == Some(INS_STEAM_COLLECTION_ID)
            && existing_value.get("name").and_then(Value::as_str) == Some(INS_STEAM_COLLECTION_NAME)
            && existing_ids == desired
            && existing_removed
        {
            return Ok(false);
        }
    }

    let version = next_cloud_version(cloud_data);
    let value = json!({
        "id": INS_STEAM_COLLECTION_ID,
        "name": INS_STEAM_COLLECTION_NAME,
        "added": desired,
        "removed": [],
    });
    let entry = json!([
        key.clone(),
        {
            "key": key,
            "timestamp": now_unix_seconds(),
            "value": serde_json::to_string(&value)?,
            "version": version.to_string(),
            "conflictResolutionMethod": "custom",
            "strMethodId": "union-collections",
        }
    ]);
    if let Some(index) = existing_index {
        cloud_data[index] = entry;
    } else {
        cloud_data.push(entry);
    }
    Ok(true)
}

fn find_vdf_quoted_value(text: &str, key: &str) -> Option<(usize, usize)> {
    let token = format!("\"{key}\"");
    let start = text.find(&token)?;
    let bytes = text.as_bytes();
    let mut cursor = start + token.len();
    while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b'"') {
        return None;
    }
    let value_start = cursor + 1;
    let mut escaped = false;
    for (offset, ch) in text[value_start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '"' => return Some((value_start, value_start + offset)),
            _ => {}
        }
    }
    None
}

fn unescape_vdf_string(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        match chars.next() {
            Some('"') => result.push('"'),
            Some('\\') => result.push('\\'),
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('t') => result.push('\t'),
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

fn escape_vdf_string(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => result.push_str("\\\\"),
            '"' => result.push_str("\\\""),
            _ => result.push(ch),
        }
    }
    result
}

fn prepare_localconfig_update(path: &Path, desired: &[u32]) -> Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let Some((start, end)) = find_vdf_quoted_value(&text, "user-collections") else {
        return Ok(None);
    };
    let collections_json = unescape_vdf_string(&text[start..end]);
    let Value::Object(mut collections) = serde_json::from_str::<Value>(&collections_json)
        .with_context(|| format!("Failed to parse user-collections in {}", path.display()))?
    else {
        bail!(
            "Invalid user-collections value in {}: expected a JSON object",
            path.display()
        );
    };

    let changed = if desired.is_empty() {
        collections.remove(INS_STEAM_COLLECTION_ID).is_some()
    } else {
        let entry = json!({
            "id": INS_STEAM_COLLECTION_ID,
            "added": desired,
            "removed": [],
        });
        if collections.get(INS_STEAM_COLLECTION_ID) == Some(&entry) {
            false
        } else {
            collections.insert(INS_STEAM_COLLECTION_ID.to_string(), entry);
            true
        }
    };
    if !changed {
        return Ok(None);
    }

    let new_json = serde_json::to_string(&Value::Object(collections))?;
    let escaped = escape_vdf_string(&new_json);
    let mut new_text = String::with_capacity(text.len() + escaped.len());
    new_text.push_str(&text[..start]);
    new_text.push_str(&escaped);
    new_text.push_str(&text[end..]);
    Ok(Some(new_text))
}

fn backup_file(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow!("Invalid file path: {}", path.display()))?;
    let mut backup_name = file_name.to_os_string();
    backup_name.push(".ins.bak");
    let backup_path = path.with_file_name(backup_name);
    std::fs::copy(path, &backup_path)
        .with_context(|| format!("Failed to backup {}", path.display()))?;
    Ok(())
}

fn write_text_atomic(path: &Path, content: &str) -> Result<()> {
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow!("Invalid file path: {}", path.display()))?;
    let mut temp_name = file_name.to_os_string();
    temp_name.push(format!(".ins-tmp-{}", std::process::id()));
    let temp_path = path.with_file_name(temp_name);
    std::fs::write(&temp_path, content)
        .with_context(|| format!("Failed to write {}", temp_path.display()))?;
    if let Err(first_error) = std::fs::rename(&temp_path, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
            if std::fs::rename(&temp_path, path).is_ok() {
                return Ok(());
            }
        }
        let _ = std::fs::remove_file(&temp_path);
        return Err(anyhow!(first_error))
            .with_context(|| format!("Failed to replace {}", path.display()));
    }
    Ok(())
}

fn sync_ins_collection(userdata_dir: &Path, shortcuts: &[SteamShortcut]) -> Result<()> {
    let cloud_dir = cloudstorage_dir(userdata_dir);
    let Some(cloud_path) = collection_namespace_path(&cloud_dir) else {
        return Ok(());
    };

    let content = std::fs::read_to_string(&cloud_path)
        .with_context(|| format!("Failed to read {}", cloud_path.display()))?;
    let Value::Array(mut cloud_data) = serde_json::from_str::<Value>(&content)
        .with_context(|| format!("Failed to parse {}", cloud_path.display()))?
    else {
        bail!(
            "Invalid Steam cloud storage file {}: expected a JSON array",
            cloud_path.display()
        );
    };

    let desired = ins_collection_app_ids(shortcuts);
    let cloud_changed = update_cloud_ins_collection(&mut cloud_data, &desired)?;
    let localconfig_path = userdata_dir.join("config").join("localconfig.vdf");
    let localconfig_update = prepare_localconfig_update(&localconfig_path, &desired)?;

    if cloud_changed {
        let serialized = serde_json::to_string(&Value::Array(cloud_data))?;
        backup_file(&cloud_path)?;
        write_text_atomic(&cloud_path, &serialized)?;
    }
    if let Some(new_text) = localconfig_update {
        backup_file(&localconfig_path)?;
        write_text_atomic(&localconfig_path, &new_text)?;
    }
    Ok(())
}

fn sync_ins_collection_best_effort(
    userdata_dir: &Path,
    shortcuts: &[SteamShortcut],
    steam_running: bool,
) {
    if steam_running {
        return;
    }
    if let Err(error) = sync_ins_collection(userdata_dir, shortcuts) {
        eprintln!(
            "Warning: Steam shortcut updated, but the '{}' Steam collection could not be updated: {:#}",
            INS_STEAM_COLLECTION_NAME, error
        );
    }
}

/// Reconcile existing ins-managed shortcuts into the dedicated Steam collection.
///
/// This is a silent no-op while Steam is running so the caller can safely invoke
/// it when opening the game menu after upgrading.
pub fn reconcile_ins_collection() {
    if is_steam_running() {
        return;
    }
    let Ok(userdata_dirs) = find_steam_userdata_dirs() else {
        return;
    };
    for userdata_dir in userdata_dirs {
        let vdf_path = shortcuts_vdf_path(&userdata_dir);
        if !vdf_path.exists() {
            continue;
        }
        let Ok(shortcuts) = read_shortcuts_vdf(&vdf_path) else {
            continue;
        };
        if let Err(error) = sync_ins_collection(&userdata_dir, &shortcuts) {
            eprintln!(
                "Warning: Could not update the '{}' Steam collection: {:#}",
                INS_STEAM_COLLECTION_NAME, error
            );
        }
    }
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

    fn setup_collection_userdata(
        root: &Path,
        namespace_entries: Value,
        namespace_files: &[(&str, Value)],
        local_collections: Value,
    ) -> PathBuf {
        let userdata = root.join("userdata").join("123456");
        let config = userdata.join("config");
        let cloud = config.join("cloudstorage");
        std::fs::create_dir_all(&cloud).unwrap();
        std::fs::write(
            cloud.join("cloud-storage-namespaces.json"),
            serde_json::to_string(&namespace_entries).unwrap(),
        )
        .unwrap();
        for (id, content) in namespace_files {
            std::fs::write(
                cloud.join(format!("cloud-storage-namespace-{id}.json")),
                serde_json::to_string(content).unwrap(),
            )
            .unwrap();
        }
        let local_json = serde_json::to_string(&local_collections).unwrap();
        let local_text = format!(
            "\t\"user-collections\"\t\t\"{}\"\n\t\"Other\"\t\t\"1\"\n",
            escape_vdf_string(&local_json)
        );
        std::fs::write(config.join("localconfig.vdf"), local_text).unwrap();
        userdata
    }

    fn local_collections(userdata: &Path) -> Value {
        let text =
            std::fs::read_to_string(userdata.join("config").join("localconfig.vdf")).unwrap();
        let (start, end) = find_vdf_quoted_value(&text, "user-collections").unwrap();
        serde_json::from_str(&unescape_vdf_string(&text[start..end])).unwrap()
    }

    fn cloud_collection_entry(cloud_path: &Path, key: &str) -> Option<Value> {
        let cloud: Value =
            serde_json::from_str(&std::fs::read_to_string(cloud_path).unwrap()).unwrap();
        cloud
            .as_array()?
            .iter()
            .find(|entry| {
                entry
                    .as_array()
                    .and_then(|parts| parts.first())
                    .and_then(Value::as_str)
                    == Some(key)
            })
            .cloned()
    }

    fn test_ins_shortcut(name: &str, app_id: u32) -> SteamShortcut {
        let mut shortcut = SteamShortcut::new(name, "/bin/ins", "/bin", "game launch");
        shortcut.app_id = Some(app_id);
        shortcut.tags = vec![INS_SHORTCUT_TAG.to_string()];
        shortcut
    }

    #[test]
    fn collection_sync_tracks_only_ins_shortcuts_and_preserves_other_collections() {
        let temp = tempfile::tempdir().unwrap();
        let existing_collection = json!([
            "user-collections.existing",
            {
                "key": "user-collections.existing",
                "timestamp": 123,
                "value": "{\"id\":\"existing\",\"name\":\"Existing\",\"added\":[42],\"removed\":[]}",
                "version": "9"
            }
        ]);
        let other_entry = json!(["unrelated-key", {"value": "keep me"}]);
        let namespace_entries = json!([[3, "0"], [1, "1113"]]);
        let namespace_1 = json!([other_entry.clone(), existing_collection.clone()]);
        let namespace_3 = json!([]);
        let local_existing = json!({
            "existing": {"id": "existing", "added": [42], "removed": []}
        });
        let userdata = setup_collection_userdata(
            temp.path(),
            namespace_entries,
            &[("3", namespace_3), ("1", namespace_1)],
            local_existing,
        );

        let ins_game = test_ins_shortcut("Halo (ins)", 2_000_000_001);
        let mut ins_menu = SteamShortcut::new(
            GAME_MENU_SHORTCUT_NAME,
            "/bin/ins",
            "/bin",
            "game menu --gui",
        );
        ins_menu.app_id = Some(2_000_000_002);
        let ordinary = SteamShortcut::new("Discord", "/usr/bin/discord", "/usr/bin", "");
        let shortcuts = vec![ins_game.clone(), ins_menu.clone(), ordinary.clone()];

        sync_ins_collection(&userdata, &shortcuts).unwrap();

        let cloud_path = cloudstorage_dir(&userdata).join("cloud-storage-namespace-1.json");
        let cloud: Value =
            serde_json::from_str(&std::fs::read_to_string(&cloud_path).unwrap()).unwrap();
        assert_eq!(cloud[0], other_entry);
        assert_eq!(cloud[1], existing_collection);

        let entry = cloud_collection_entry(&cloud_path, "user-collections.ins-games").unwrap();
        let meta = entry[1].as_object().unwrap();
        assert_eq!(meta["key"], "user-collections.ins-games");
        assert_eq!(meta["version"], "10");
        assert_eq!(meta["conflictResolutionMethod"], "custom");
        assert_eq!(meta["strMethodId"], "union-collections");
        let value: Value = serde_json::from_str(meta["value"].as_str().unwrap()).unwrap();
        assert_eq!(value["id"], "ins-games");
        assert_eq!(value["name"], "ins");
        assert_eq!(
            value["added"],
            json!([ins_game.effective_app_id(), ins_menu.effective_app_id()])
        );
        assert_eq!(value["removed"], json!([]));

        let collections = local_collections(&userdata);
        assert_eq!(
            collections["existing"],
            json!({"id": "existing", "added": [42], "removed": []})
        );
        assert_eq!(
            collections["ins-games"],
            json!({
                "id": "ins-games",
                "added": [ins_game.effective_app_id(), ins_menu.effective_app_id()],
                "removed": []
            })
        );
        assert!(collections["ins-games"].get("name").is_none());
        assert!(
            cloudstorage_dir(&userdata)
                .join("cloud-storage-namespace-1.json.ins.bak")
                .exists()
        );
        assert!(
            userdata
                .join("config")
                .join("localconfig.vdf.ins.bak")
                .exists()
        );

        // A second sync with the same membership is a no-op.
        let cloud_before = std::fs::read_to_string(&cloud_path).unwrap();
        let local_before =
            std::fs::read_to_string(userdata.join("config").join("localconfig.vdf")).unwrap();
        sync_ins_collection(&userdata, &shortcuts).unwrap();
        assert_eq!(std::fs::read_to_string(&cloud_path).unwrap(), cloud_before);
        assert_eq!(
            std::fs::read_to_string(userdata.join("config").join("localconfig.vdf")).unwrap(),
            local_before
        );

        // Removing the last ins shortcut tombstones the collection.
        sync_ins_collection(&userdata, &[ordinary]).unwrap();
        let entry = cloud_collection_entry(&cloud_path, "user-collections.ins-games").unwrap();
        let meta = entry[1].as_object().unwrap();
        assert_eq!(meta["is_deleted"], true);
        assert!(meta.get("value").is_none());
        let collections = local_collections(&userdata);
        assert!(collections.get("ins-games").is_none());
        assert_eq!(
            collections["existing"],
            json!({"id": "existing", "added": [42], "removed": []})
        );
    }

    #[test]
    fn collection_sync_uses_namespace_containing_collections() {
        let temp = tempfile::tempdir().unwrap();
        let namespace_entries = json!([[3, "0"], [5, "12"]]);
        let namespace_3 = json!([]);
        let namespace_5 = json!([
            "user-collections.existing",
            {
                "key": "user-collections.existing",
                "timestamp": 1,
                "value": "{\"id\":\"existing\",\"name\":\"Existing\",\"added\":[1],\"removed\":[]}",
                "version": "4"
            }
        ]);
        let userdata = setup_collection_userdata(
            temp.path(),
            namespace_entries,
            &[("3", namespace_3), ("5", namespace_5)],
            json!({}),
        );

        sync_ins_collection(&userdata, &[test_ins_shortcut("Halo (ins)", 2_000_000_003)]).unwrap();

        let cloud_dir = cloudstorage_dir(&userdata);
        assert_eq!(
            std::fs::read_to_string(cloud_dir.join("cloud-storage-namespace-3.json")).unwrap(),
            "[]"
        );
        assert!(
            cloud_collection_entry(
                &cloud_dir.join("cloud-storage-namespace-5.json"),
                "user-collections.ins-games"
            )
            .is_some()
        );
    }

    #[test]
    fn collection_sync_refuses_malformed_cloud_storage() {
        let temp = tempfile::tempdir().unwrap();
        let userdata = setup_collection_userdata(
            temp.path(),
            json!([[1, "1"]]),
            &[("1", json!([]))],
            json!({}),
        );
        let cloud_path = cloudstorage_dir(&userdata).join("cloud-storage-namespace-1.json");
        std::fs::write(&cloud_path, "not valid json").unwrap();

        let error =
            sync_ins_collection(&userdata, &[test_ins_shortcut("Halo (ins)", 2_000_000_004)])
                .unwrap_err();
        assert!(error.to_string().contains("Failed to parse"));
        assert_eq!(
            std::fs::read_to_string(&cloud_path).unwrap(),
            "not valid json"
        );
    }
}
