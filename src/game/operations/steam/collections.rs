use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::game::operations::GAME_MENU_SHORTCUT_NAME;

use super::{
    SteamShortcut, find_steam_userdata_dirs, is_steam_running, read_shortcuts_vdf,
    shortcuts_vdf_path,
};

pub(super) const INS_SHORTCUT_TAG: &str = "ins-game";
pub const INS_STEAM_COLLECTION_NAME: &str = "ins";
const INS_STEAM_COLLECTION_ID: &str = "ins-games";
const INS_COLLECTION_KEY_PREFIX: &str = "user-collections.";

fn cloudstorage_dir(userdata_dir: &Path) -> PathBuf {
    userdata_dir.join("config").join("cloudstorage")
}

fn collection_key() -> String {
    format!("{INS_COLLECTION_KEY_PREFIX}{INS_STEAM_COLLECTION_ID}")
}

pub(super) fn is_ins_managed_shortcut(shortcut: &SteamShortcut) -> bool {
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

pub(super) fn sync_ins_collection_best_effort(
    userdata_dir: &Path,
    shortcuts: &[SteamShortcut],
    steam_running: bool,
) {
    if steam_running {
        return;
    }
    if let Err(error) = sync_ins_collection(userdata_dir, shortcuts) {
        eprintln!(
            "Warning: Steam shortcut changes applied, but the '{}' Steam collection could not be updated: {:#}",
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

#[cfg(test)]
mod tests {
    use super::*;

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
