//! Data structures for Ludusavi manifest parsing

use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde::de::IgnoredAny;
use walkdir::WalkDir;

/// Root manifest structure: game_name -> GameEntry
pub type LudusaviManifest = HashMap<String, GameEntry>;

/// A single game entry in the manifest
#[derive(Debug, Clone, Deserialize)]
pub struct GameEntry {
    #[serde(default)]
    pub files: HashMap<String, FileEntry>,
    #[serde(default)]
    pub alias: Option<String>,
    /// Only the install directory *names* are used. The values are arbitrary
    /// YAML mappings that the scanner never reads, so skip building a full
    /// [`serde_yaml::Value`] tree for each of the tens of thousands of entries.
    #[serde(default, rename = "installDir")]
    pub install_dir: HashMap<String, IgnoredAny>,
}

/// A file/directory entry with constraints and tags
#[derive(Debug, Clone, Deserialize)]
pub struct FileEntry {
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub when: Vec<FileConstraint>,
}

/// OS constraint for a file entry
#[derive(Debug, Clone, Deserialize)]
pub struct FileConstraint {
    #[serde(default)]
    pub os: Option<String>,
}

/// A discovered save from a wine prefix scan
#[derive(Debug, Clone)]
pub struct DiscoveredWineSave {
    pub game_name: String,
    pub save_path: String,
    pub tags: Vec<String>,
    pub from_store_user_id: bool,
}

impl DiscoveredWineSave {
    pub fn new(
        game_name: String,
        save_path: String,
        tags: Vec<String>,
        from_store_user_id: bool,
    ) -> Self {
        Self {
            game_name,
            save_path,
            tags,
            from_store_user_id,
        }
    }

    /// Returns true if this entry has a 'save' tag
    pub fn is_save(&self) -> bool {
        self.tags.iter().any(|t| t == "save")
    }

    /// Returns true if this entry has a 'config' tag
    pub fn is_config(&self) -> bool {
        self.tags.iter().any(|t| t == "config")
    }

    fn store_user_id_match_quality(&self) -> u8 {
        if !self.from_store_user_id {
            return 0;
        }

        let Some(name) = Path::new(&self.save_path)
            .file_name()
            .and_then(|x| x.to_str())
        else {
            return 2;
        };

        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "cache" | "caches" | "config" | "logs" | "preferences" | "settings" | "temp" | "tmp"
        ) {
            return 3;
        }

        if name.chars().all(|c| c.is_ascii_digit()) {
            return 0;
        }

        if name.len() >= 8 && name.chars().all(|c| c.is_ascii_hexdigit()) {
            return 0;
        }

        let hex_without_hyphens: String = name.chars().filter(|&c| c != '-').collect();
        if name.contains('-')
            && hex_without_hyphens.len() >= 8
            && hex_without_hyphens.chars().all(|c| c.is_ascii_hexdigit())
        {
            return 0;
        }

        1
    }
}

/// Sort key for picking the most useful save path of a game.
///
/// Lower is better. The first three fields are behavioural preferences, the
/// next is store-user-id quality, then depth and finally path length.
type SaveRank = (bool, bool, bool, u8, usize, usize);

/// A broad manifest pattern can match an empty directory or settings alone.
/// Require a file that can serve as evidence of save data.
pub(crate) fn has_save_data(path: &Path) -> bool {
    WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .any(|entry| {
            entry
                .path()
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_none_or(|stem| {
                    let stem = stem.to_ascii_lowercase();
                    let stem = stem
                        .strip_suffix("_backup")
                        .or_else(|| stem.strip_suffix("-backup"))
                        .unwrap_or(&stem);
                    !matches!(
                        stem,
                        "config" | "preferences" | "prefs" | "settings" | "userprefs"
                    ) && !stem.ends_with("_userprefs")
                        && !stem.ends_with("-userprefs")
                })
        })
}

fn semantic_rank(save: &DiscoveredWineSave) -> SaveRank {
    let path = Path::new(&save.save_path);
    let is_dir = path.is_dir();
    let depth = path.components().count();

    (
        !is_dir,
        !save.is_save(),
        save.is_config(),
        save.store_user_id_match_quality(),
        depth,
        save.save_path.len(),
    )
}

/// Total size of a file or directory tree, in bytes.
///
/// Iterative and cycle-safe: directory symlinks are counted as links, never
/// descended into, so a self-referential link can not hang the scan.
fn entry_size(path: &Path) -> u64 {
    let Ok(metadata) = fs::metadata(path) else {
        return 0;
    };

    if metadata.is_file() {
        return metadata.len();
    }

    if !metadata.is_dir() {
        return 0;
    }

    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];

    while let Some(directory) = stack.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };

        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_dir() {
                stack.push(entry.path());
            } else if let Ok(metadata) = entry.metadata() {
                total = total.saturating_add(metadata.len());
            }
        }
    }

    total
}

/// A save grouped with the rank computed for it.
///
/// Directory sizes are only needed to break exact rank ties, so they are
/// computed on first use and memoised in the `Cell` instead of being resolved
/// for every save up front.
struct RankedSave {
    rank: SaveRank,
    size: Cell<Option<u64>>,
    save: DiscoveredWineSave,
}

impl RankedSave {
    fn new(save: DiscoveredWineSave) -> Self {
        let rank = semantic_rank(&save);
        Self {
            rank,
            size: Cell::new(None),
            save,
        }
    }

    fn size(&self) -> u64 {
        if let Some(size) = self.size.get() {
            return size;
        }

        let size = entry_size(Path::new(&self.save.save_path));
        self.size.set(Some(size));
        size
    }
}

pub fn choose_primary_save(saves: Vec<DiscoveredWineSave>) -> Option<DiscoveredWineSave> {
    let mut ranked: Vec<RankedSave> = saves
        .into_iter()
        .filter(DiscoveredWineSave::is_save)
        .map(RankedSave::new)
        .collect();

    if ranked.is_empty() {
        return None;
    }

    // Ranks are precomputed so the comparator never touches the filesystem for
    // anything but the rare exact tie, which keeps the ordering deterministic.
    ranked.sort_by(|left, right| {
        left.rank
            .cmp(&right.rank)
            .then_with(|| right.size().cmp(&left.size()))
    });

    ranked
        .into_iter()
        .find(|ranked| has_save_data(Path::new(&ranked.save.save_path)))
        .map(|ranked| ranked.save)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_save_skips_empty_and_settings_only_matches() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let empty = temp.path().join("empty");
        fs::create_dir(&empty)?;
        fs::create_dir(empty.join("nested"))?;
        let preferences = temp.path().join("Preferences.sav");
        fs::write(&preferences, b"settings")?;
        let preferences_backup = empty.join("nested").join("Preferences_backup.sav");
        fs::write(&preferences_backup, b"settings backup")?;
        let slot = temp.path().join("SaveSlot_1.sav");
        let candidate = |path: &Path| {
            DiscoveredWineSave::new(
                "Game".into(),
                path.display().to_string(),
                vec!["save".into()],
                false,
            )
        };
        assert!(
            choose_primary_save(vec![
                candidate(&empty),
                candidate(&preferences),
                candidate(&preferences_backup),
            ])
            .is_none()
        );
        fs::write(&slot, b"save")?;
        let chosen = choose_primary_save(vec![
            candidate(&empty),
            candidate(&preferences),
            candidate(&slot),
        ]);
        assert_eq!(
            chosen.map(|save| save.save_path),
            Some(slot.display().to_string())
        );
        Ok(())
    }

    #[test]
    fn choose_primary_save_prefers_directory_over_config_file() {
        let temp = tempfile::tempdir().unwrap();
        let save_dir = temp.path().join("Terraria");
        std::fs::create_dir_all(&save_dir).unwrap();
        std::fs::write(save_dir.join("slot.dat"), "save").unwrap();
        let config_file = save_dir.join("config.json");
        std::fs::write(&config_file, "{}").unwrap();

        let selected = choose_primary_save(vec![
            DiscoveredWineSave::new(
                "Terraria".to_string(),
                config_file.display().to_string(),
                vec!["config".to_string()],
                false,
            ),
            DiscoveredWineSave::new(
                "Terraria".to_string(),
                save_dir.display().to_string(),
                vec!["save".to_string()],
                false,
            ),
        ])
        .unwrap();

        assert_eq!(selected.save_path, save_dir.display().to_string());
    }

    #[test]
    fn choose_primary_save_uses_size_only_for_semantic_ties() {
        let temp = tempfile::tempdir().unwrap();
        let game_root = temp.path().join("Terraria");
        let small_dir = game_root.join("slot-a");
        let large_dir = game_root.join("slot-b");
        std::fs::create_dir_all(&small_dir).unwrap();
        std::fs::create_dir_all(&large_dir).unwrap();
        std::fs::write(small_dir.join("save1.dat"), [0_u8; 4]).unwrap();
        std::fs::write(large_dir.join("save1.dat"), [0_u8; 64]).unwrap();

        let selected = choose_primary_save(vec![
            DiscoveredWineSave::new(
                "Terraria".to_string(),
                small_dir.display().to_string(),
                vec!["save".to_string()],
                false,
            ),
            DiscoveredWineSave::new(
                "Terraria".to_string(),
                large_dir.display().to_string(),
                vec!["save".to_string()],
                false,
            ),
        ])
        .unwrap();

        assert_eq!(selected.save_path, large_dir.display().to_string());
    }

    #[test]
    fn choose_primary_save_ignores_config_only_matches() {
        let temp = tempfile::tempdir().unwrap();
        let config_file = temp.path().join("ACU.ini");
        std::fs::write(&config_file, "{}").unwrap();

        let selected = choose_primary_save(vec![DiscoveredWineSave::new(
            "Assassin's Creed Unity".to_string(),
            config_file.display().to_string(),
            vec!["config".to_string()],
            false,
        )]);

        assert!(selected.is_none());
    }

    #[test]
    fn choose_primary_save_prefers_shorter_path_before_size() {
        // Path length is part of the rank, so the larger file loses even
        // though it would win on the size tiebreaker.
        let temp = tempfile::tempdir().unwrap();
        let short = temp.path().join("a.dat");
        let long = temp.path().join("b-longer-name.dat");
        std::fs::write(&short, [0_u8; 1]).unwrap();
        std::fs::write(&long, [0_u8; 4096]).unwrap();

        let selected = choose_primary_save(vec![
            DiscoveredWineSave::new(
                "Game".to_string(),
                long.display().to_string(),
                vec!["save".to_string()],
                false,
            ),
            DiscoveredWineSave::new(
                "Game".to_string(),
                short.display().to_string(),
                vec!["save".to_string()],
                false,
            ),
        ])
        .unwrap();

        assert_eq!(selected.save_path, short.display().to_string());
    }

    #[test]
    fn entry_size_does_not_recurse_through_directory_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("save");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("data.bin"), [0_u8; 32]).unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
        }

        // Must terminate without walking the self-referential link.
        let size = entry_size(&root);
        assert!(
            size >= 32,
            "expected the real file to be counted, got {size}"
        );
        assert!(
            size < 4096,
            "expected no recursion into the symlink, got {size}"
        );
    }

    #[test]
    fn install_dir_values_are_ignored() {
        let entry: GameEntry = serde_yaml::from_str(
            r#"
files: {}
installDir:
  SomeGame: {}
  NestedGame:
    key: [1, 2, 3]
"#,
        )
        .unwrap();

        let mut names: Vec<_> = entry.install_dir.into_keys().collect();
        names.sort();
        assert_eq!(names, vec!["NestedGame", "SomeGame"]);
    }
}
