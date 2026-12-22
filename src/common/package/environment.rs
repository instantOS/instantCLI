//! Runtime PATH hydration for launchers with a minimal environment.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::mise_binary;
use crate::common::shell::is_appimage;

fn merge_path_entries(existing: &[PathBuf], additions: &[PathBuf], prepend: bool) -> Vec<PathBuf> {
    let mut merged = Vec::new();
    let mut push = |entry: &PathBuf| {
        if !entry.as_os_str().is_empty() && !merged.contains(entry) {
            merged.push(entry.clone());
        }
    };

    if prepend {
        for entry in additions {
            push(entry);
        }
        for entry in existing {
            push(entry);
        }
    } else {
        for entry in existing {
            push(entry);
        }
        for entry in additions {
            push(entry);
        }
    }
    merged
}

fn path_has_mise_entry(entries: &[PathBuf], data_home: &Path) -> bool {
    let mise_root = data_home.join("mise");
    entries.iter().any(|entry| entry.starts_with(&mise_root))
}

fn path_has_home_entry(entries: &[PathBuf], home: &Path) -> bool {
    entries.iter().any(|entry| entry.starts_with(home))
}

fn mise_managed_paths(mise: &Path) -> Vec<PathBuf> {
    let Ok(output) = Command::new(mise)
        .args(["env", "--paths"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect()
}

/// Add MISE-managed tools and standard per-user binary directories to PATH when
/// the launcher did not provide a full login-shell environment.
///
/// Steam shortcuts run with a minimal PATH (`/usr/bin:/bin`), while the usual
/// desktop session already includes the MISE paths. AppImage launches keep
/// their bundled tools ahead of the appended MISE entries; raw-binary launches
/// prepend MISE entries so they match a normal desktop shell.
pub fn hydrate_process_path() {
    let Some(data_home) = dirs::data_dir() else {
        return;
    };
    let Some(home) = dirs::home_dir() else {
        return;
    };

    let current = env::var_os("PATH").unwrap_or_default();
    let existing: Vec<PathBuf> = env::split_paths(&current).collect();
    // A normal desktop login already provides the user's PATH. Only launchers
    // stripped down to system directories need to discover MISE tools.
    if path_has_mise_entry(&existing, &data_home) || path_has_home_entry(&existing, &home) {
        return;
    }

    let mut additions = Vec::new();
    if let Some(mise) = mise_binary() {
        additions.extend(mise_managed_paths(&mise));
    }
    for directory in [
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        data_home.join("mise").join("shims"),
    ] {
        if directory.is_dir() {
            additions.push(directory);
        }
    }
    if additions.is_empty() {
        return;
    }

    let merged = merge_path_entries(&existing, &additions, !is_appimage());
    if let Ok(path) = env::join_paths(merged) {
        // SAFETY: hydration runs once at startup before commands spawn children.
        unsafe { env::set_var("PATH", path) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_path_entries_deduplicates_and_respects_order() {
        let existing = vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")];
        let additions = vec![PathBuf::from("/mise/bin"), PathBuf::from("/usr/bin")];

        assert_eq!(
            merge_path_entries(&existing, &additions, true),
            vec![
                PathBuf::from("/mise/bin"),
                PathBuf::from("/usr/bin"),
                PathBuf::from("/bin"),
            ]
        );
        assert_eq!(
            merge_path_entries(&existing, &additions, false),
            vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/bin"),
                PathBuf::from("/mise/bin"),
            ]
        );
    }

    #[test]
    fn detects_existing_user_and_mise_path_entries() {
        let home = Path::new("/home/deck");
        let data_home = Path::new("/home/deck/.local/share");
        assert!(!path_has_mise_entry(
            &[PathBuf::from("/usr/bin"), PathBuf::from("/bin")],
            data_home
        ));
        assert!(path_has_mise_entry(
            &[PathBuf::from("/home/deck/.local/share/mise/shims")],
            data_home
        ));
        assert!(!path_has_home_entry(
            &[PathBuf::from("/usr/bin"), PathBuf::from("/bin")],
            home
        ));
        assert!(path_has_home_entry(
            &[PathBuf::from("/home/deck/.local/bin")],
            home
        ));
    }
}
