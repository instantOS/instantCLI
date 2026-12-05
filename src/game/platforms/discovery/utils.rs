//! Shared helpers for game save auto-discovery
//!
//! Small, emulator-agnostic utilities used by the individual discovery
//! modules:
//!
//! - Display-name derivation from file paths (with and without
//!   `[...]` bracket-group stripping).
//! - Parsing `Paths\recentFiles=` and `Paths\gamedirs\N\path=` lines
//!   from `qt-config.ini`-style configuration files.
//! - Direct existence checks for emulator install directories.

use std::path::{Path, PathBuf};

/// Derive a display name from a ROM file path.
///
/// Uses the filename stem and strips any `[...]` bracket groups that
/// some naming conventions include. Falls back to the raw stem.
pub(crate) fn display_name_from_path(path: &Path) -> String {
    let stem = match path.file_stem().and_then(|s| s.to_str()) {
        Some(s) => s,
        None => return path.to_string_lossy().to_string(),
    };

    let cleaned = strip_bracket_groups(stem);
    if cleaned.is_empty() {
        stem.to_string()
    } else {
        cleaned
    }
}

/// Derive a display name from a save/memory-card file path.
///
/// Uses the filename stem (without extension) and returns `None` when
/// the stem is not valid UTF-8.
pub(crate) fn display_name_from_stem(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
}

/// Remove all `[...]` bracket groups from a string and trim whitespace.
pub(crate) fn strip_bracket_groups(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut depth = 0u32;

    for ch in s.chars() {
        match ch {
            '[' => depth += 1,
            ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => result.push(ch),
            _ => {}
        }
    }

    result.trim().to_string()
}

/// Read path settings from either a `[Paths]` section or flattened `Paths\` keys.
fn path_settings(config: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut in_paths = false;
    config.lines().map(str::trim).filter_map(move |line| {
        if line.starts_with('[') {
            in_paths = line == "[Paths]";
            return None;
        }
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        let key = if in_paths {
            key
        } else {
            key.strip_prefix("Paths\\")?
        };
        Some((key, value.trim()))
    })
}

/// Parse the recent file list, optionally wrapped in double quotes.
pub(crate) fn parse_recent_files(config: &str) -> Vec<PathBuf> {
    path_settings(config)
        .find(|(key, value)| *key == "recentFiles" && !value.is_empty())
        .into_iter()
        .flat_map(|(_, value)| value.trim_matches('"').split(", "))
        .map(|entry| entry.trim().trim_matches('"'))
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Parse configured game directories, skipping virtual and missing directories.
pub(crate) fn parse_game_directories(config: &str, skip_names: &[&str]) -> Vec<PathBuf> {
    path_settings(config)
        .filter(|(key, _)| key.starts_with("gamedirs\\") && key.ends_with("\\path"))
        .map(|(_, value)| value.trim_matches('"'))
        .filter(|value| !value.is_empty() && !skip_names.contains(value))
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- bracket stripping --

    #[test]
    fn strip_brackets_removes_groups() {
        assert_eq!(strip_bracket_groups("Name [tag1][tag2]"), "Name");
    }

    #[test]
    fn strip_brackets_preserves_plain_text() {
        assert_eq!(strip_bracket_groups("Plain Name"), "Plain Name");
    }

    #[test]
    fn strip_brackets_nested() {
        assert_eq!(strip_bracket_groups("A [outer [inner]] B"), "A  B");
    }

    #[test]
    fn strip_brackets_empty_result() {
        assert_eq!(strip_bracket_groups("[everything]"), "");
    }

    // -- display name from path --

    #[test]
    fn display_name_strips_brackets_and_extension() {
        let path = PathBuf::from("/games/My Title [AABBCCDD11223344][v0].nsp");
        assert_eq!(display_name_from_path(&path), "My Title");
    }

    #[test]
    fn display_name_plain_filename() {
        let path = PathBuf::from("/roms/cool-game.xci");
        assert_eq!(display_name_from_path(&path), "cool-game");
    }

    #[test]
    fn display_name_all_brackets_falls_back() {
        let path = PathBuf::from("/games/[AABB][v0].nsp");
        // stem is "[AABB][v0]", stripped is empty - fallback to raw stem
        assert_eq!(display_name_from_path(&path), "[AABB][v0]");
    }

    // -- display name from stem --

    #[test]
    fn display_name_stem_extracts_stem() {
        let path = PathBuf::from("/memcards/ff7_disc1.mcd");
        assert_eq!(display_name_from_stem(&path), Some("ff7_disc1".to_string()));
    }

    #[test]
    fn display_name_stem_handles_spaces() {
        let path = PathBuf::from("/memcards/Final Fantasy VII.mcr");
        assert_eq!(
            display_name_from_stem(&path),
            Some("Final Fantasy VII".to_string())
        );
    }

    #[test]
    fn display_name_stem_no_extension() {
        let path = PathBuf::from("/memcards/MemoryCard1");
        assert_eq!(
            display_name_from_stem(&path),
            Some("MemoryCard1".to_string())
        );
    }

    // -- recent files parsing --

    #[test]
    fn parse_recent_files_extracts_paths() {
        let config = concat!(
            "[UI]\n",
            "theme=dark\n",
            "\n",
            "Paths\\recentFiles=\"/mnt/a/one.nsp, /mnt/b/two.xci\"\n",
            "\n",
            "Paths\\gamedirs\\size=1\n",
        );
        let paths = parse_recent_files(config);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], PathBuf::from("/mnt/a/one.nsp"));
        assert_eq!(paths[1], PathBuf::from("/mnt/b/two.xci"));
    }

    #[test]
    fn parse_recent_files_empty_value() {
        let paths = parse_recent_files("Paths\\recentFiles=\"\"");
        assert!(paths.is_empty());
    }

    #[test]
    fn parse_recent_files_missing_key() {
        let paths = parse_recent_files("[UI]\ntheme=dark\n");
        assert!(paths.is_empty());
    }

    // -- game directories parsing --

    #[test]
    fn parse_game_directories_skips_listed_names() {
        let config = concat!(
            "Paths\\gamedirs\\1\\path=SDMC\n",
            "Paths\\gamedirs\\2\\path=UserNAND\n",
            "Paths\\gamedirs\\3\\path=SysNAND\n",
            "Paths\\gamedirs\\4\\path=/tmp\n",
        );
        let dirs = parse_game_directories(config, &["SDMC", "UserNAND", "SysNAND"]);
        assert!(dirs.iter().all(|d| {
            let name = d.to_string_lossy();
            !["SDMC", "UserNAND", "SysNAND"].contains(&name.as_ref())
        }));
        // Note: /tmp exists on most systems, so it may or may not be
        // included depending on the environment; only the skips matter.
    }
}
