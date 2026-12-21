//! Wine prefix scanner: reverse-lookup saves from Ludusavi manifest

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::Result;
use glob::glob;
use serde::{Deserialize, Serialize};

use super::cache;
use super::manifest;
use super::types::{DiscoveredWineSave, FileConstraint, LudusaviManifest, choose_primary_save};

static WINDOWS_MANIFEST: OnceLock<std::result::Result<Vec<WindowsGameEntry>, String>> =
    OnceLock::new();
const STORE_USER_ID_PLACEHOLDER: &str = "<storeUserId>";

#[derive(Clone, Copy)]
pub struct WinePrefixScanOptions<'a> {
    pub prefix: &'a Path,
    pub install_hint_root: Option<&'a Path>,
    pub focus_manifest_entries: bool,
    /// Hard filter applied to manifest game names before any path expansion.
    ///
    /// Callers that already know which title they are looking for (Steam, Epic,
    /// …) can use this to skip expanding tens of thousands of unrelated
    /// patterns. When set, an empty match set stays empty instead of falling
    /// back to the full manifest.
    pub name_filter: Option<&'a dyn Fn(&str) -> bool>,
}

impl std::fmt::Debug for WinePrefixScanOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WinePrefixScanOptions")
            .field("prefix", &self.prefix)
            .field("install_hint_root", &self.install_hint_root)
            .field("focus_manifest_entries", &self.focus_manifest_entries)
            .field("name_filter", &self.name_filter.is_some())
            .finish()
    }
}

impl<'a> WinePrefixScanOptions<'a> {
    pub fn new(prefix: &'a Path) -> Self {
        Self {
            prefix,
            install_hint_root: None,
            focus_manifest_entries: false,
            name_filter: None,
        }
    }

    pub fn with_install_hint_root(mut self, install_hint_root: &'a Path) -> Self {
        self.install_hint_root = Some(install_hint_root);
        self.focus_manifest_entries = true;
        self
    }

    pub fn with_name_filter(mut self, filter: &'a dyn Fn(&str) -> bool) -> Self {
        self.name_filter = Some(filter);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowsGameEntry {
    pub game_name: String,
    /// `normalize_name(game_name)`, precomputed once at build time.
    pub norm_name: String,
    pub install_dirs: Vec<String>,
    /// `normalize_name` of every install dir, precomputed once at build time.
    pub norm_install_dirs: Vec<String>,
    pub files: Vec<WindowsFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowsFileEntry {
    pub pattern: String,
    pub tags: Vec<String>,
    /// Pattern uses per-user placeholders (`<home>`, `<winAppData>`, …).
    pub needs_user: bool,
    pub has_store_user_id: bool,
    pub has_root: bool,
    pub has_base: bool,
    /// Pattern uses a machine-wide placeholder that is substituted the same way
    /// for every user (`<winProgramData>`, `<winDir>`, `<xdgData>`, `<xdgConfig>`).
    pub has_static: bool,
}

impl WindowsFileEntry {
    fn new(pattern: String, tags: Vec<String>) -> Self {
        let needs_user = pattern_uses_user_placeholders(&pattern);
        let has_store_user_id = pattern.contains(STORE_USER_ID_PLACEHOLDER);
        let has_root = pattern.contains("<root>");
        let has_base = pattern.contains("<base>");
        let has_static = pattern_uses_static_placeholders(&pattern);

        Self {
            pattern,
            tags,
            needs_user,
            has_store_user_id,
            has_root,
            has_base,
            has_static,
        }
    }

    /// True when [`WinePrefixContext::expand_paths`] cannot change the pattern.
    fn is_literal(&self) -> bool {
        !self.needs_user
            && !self.has_store_user_id
            && !self.has_root
            && !self.has_base
            && !self.has_static
    }
}

#[derive(Debug, Clone)]
struct UserPaths {
    name: String,
    win_home: String,
    win_app_data: String,
    win_local_app_data: String,
    win_local_app_data_low: String,
    win_documents: String,
}

/// Placeholder substitution context for a wine prefix
struct WinePrefixContext {
    users: Vec<UserPaths>,
    home_dir: String,
    xdg_data: String,
    xdg_config: String,
    win_program_data: String,
    win_dir: String,
    base_directories: Vec<BaseDirectory>,
    base_expansion_roots: Vec<PathBuf>,
    root_candidates: Vec<String>,
    /// Memoises directory existence checks for `<base>` candidate discovery so
    /// repeated install-dir names are only stat'ed once per prefix.
    dir_exists: RefCell<HashMap<PathBuf, bool>>,
}

#[derive(Debug, Clone)]
struct BaseDirectory {
    norm_name: String,
    path: PathBuf,
}

impl WinePrefixContext {
    fn new(options: WinePrefixScanOptions<'_>) -> Self {
        let prefix = options.prefix;
        let drive_c = prefix.join("drive_c");
        let users_dir = drive_c.join("users");
        let home_dir = dirs::home_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let xdg_data = std::env::var("XDG_DATA_HOME")
            .ok()
            .or_else(|| dirs::data_dir().map(|p| p.to_string_lossy().to_string()))
            .unwrap_or_else(|| format!("{home_dir}/.local/share"));
        let xdg_config = std::env::var("XDG_CONFIG_HOME")
            .ok()
            .or_else(|| dirs::config_dir().map(|p| p.to_string_lossy().to_string()))
            .unwrap_or_else(|| format!("{home_dir}/.config"));

        let users = if users_dir.is_dir() {
            std::fs::read_dir(&users_dir)
                .ok()
                .map(|entries| {
                    entries
                        .filter_map(|e| e.ok())
                        .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().to_string();
                            if name == "Public" || name == "All Users" {
                                return None;
                            }
                            let user_root = drive_c.join("users").join(&name);
                            Some(UserPaths {
                                name,
                                win_home: user_root.to_string_lossy().to_string(),
                                win_app_data: user_root
                                    .join("AppData")
                                    .join("Roaming")
                                    .to_string_lossy()
                                    .to_string(),
                                win_local_app_data: user_root
                                    .join("AppData")
                                    .join("Local")
                                    .to_string_lossy()
                                    .to_string(),
                                win_local_app_data_low: user_root
                                    .join("AppData")
                                    .join("LocalLow")
                                    .to_string_lossy()
                                    .to_string(),
                                win_documents: user_root
                                    .join("Documents")
                                    .to_string_lossy()
                                    .to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let base_expansion_roots = collect_base_expansion_roots(prefix, options.install_hint_root);

        Self {
            users,
            home_dir,
            xdg_data,
            xdg_config,
            win_program_data: drive_c.join("ProgramData").to_string_lossy().to_string(),
            win_dir: drive_c.join("Windows").to_string_lossy().to_string(),
            base_directories: collect_base_directories(&base_expansion_roots),
            base_expansion_roots,
            root_candidates: collect_root_candidates(&drive_c),
            dir_exists: RefCell::new(HashMap::new()),
        }
    }

    fn dir_exists(&self, path: &Path) -> bool {
        if let Some(&exists) = self.dir_exists.borrow().get(path) {
            return exists;
        }

        let exists = path.is_dir();
        self.dir_exists
            .borrow_mut()
            .insert(path.to_path_buf(), exists);
        exists
    }

    /// Substitute placeholders for a given path pattern.
    ///
    /// `base_candidates` is filled at most once per game entry: only patterns
    /// that actually contain `<base>` pay for discovering install directories.
    fn expand_paths(
        &self,
        game: &WindowsGameEntry,
        entry: &WindowsFileEntry,
        base_candidates: &OnceCell<Vec<String>>,
    ) -> Vec<String> {
        if entry.needs_user && self.users.is_empty() {
            return Vec::new();
        }

        if entry.is_literal() {
            return vec![entry.pattern.clone()];
        }

        let mut expanded = Vec::new();

        if entry.needs_user {
            expanded.reserve(self.users.len());
            for user in &self.users {
                self.expand_for_user(game, entry, Some(user), base_candidates, &mut expanded);
            }
        } else {
            self.expand_for_user(game, entry, None, base_candidates, &mut expanded);
        }

        expanded
    }

    fn expand_for_user(
        &self,
        game: &WindowsGameEntry,
        entry: &WindowsFileEntry,
        user: Option<&UserPaths>,
        base_candidates: &OnceCell<Vec<String>>,
        out: &mut Vec<String>,
    ) {
        let pattern = self.substitute_placeholders(&entry.pattern, user);

        // <root> expands to a fixed set of launcher directories.
        let root_expanded: Vec<String> = if entry.has_root {
            let mut expanded: Vec<String> = self
                .root_candidates
                .iter()
                .map(|root| pattern.replace("<root>", root))
                .collect();

            if let Some(orbit_path) = legacy_ubisoft_orbit_path(&pattern, &self.win_program_data) {
                expanded.push(orbit_path);
            }

            expanded.sort();
            expanded.dedup();
            expanded
        } else if entry.has_base || entry.has_store_user_id {
            vec![pattern.into_owned()]
        } else {
            out.push(pattern.into_owned());
            return;
        };

        // <base> expands to the game's install directory inside the prefix.
        let base_expanded: Vec<String> = if entry.has_base {
            let candidates =
                base_candidates.get_or_init(|| candidate_base_paths_for_entry(game, self));

            if candidates.is_empty() {
                return;
            }

            let mut expanded = Vec::with_capacity(root_expanded.len() * candidates.len());
            for pattern in &root_expanded {
                for base in candidates {
                    expanded.push(pattern.replace("<base>", base));
                }
            }
            expanded
        } else if entry.has_store_user_id {
            root_expanded
        } else {
            out.extend(root_expanded);
            return;
        };

        if entry.has_store_user_id {
            out.extend(
                base_expanded
                    .into_iter()
                    .map(|pattern| pattern.replace(STORE_USER_ID_PLACEHOLDER, "*")),
            );
        } else {
            out.extend(base_expanded);
        }
    }

    /// Single pass over `<...>` placeholders.
    ///
    /// Replaces per-user and machine-wide placeholders, and leaves everything
    /// else (`<root>`, `<base>`, `<storeUserId>`, unknown tokens) untouched for
    /// the later expansion stages.
    fn substitute_placeholders<'a>(
        &self,
        pattern: &'a str,
        user: Option<&UserPaths>,
    ) -> Cow<'a, str> {
        let Some(first) = pattern.find('<') else {
            return Cow::Borrowed(pattern);
        };

        let mut out = String::with_capacity(pattern.len() + 32);
        out.push_str(&pattern[..first]);
        let mut rest = &pattern[first..];

        while let Some(position) = rest.find('<') {
            out.push_str(&rest[..position]);
            let after = &rest[position..];

            let Some(end) = after.find('>') else {
                out.push_str(after);
                return Cow::Owned(out);
            };

            let token = &after[..=end];
            let replacement = match token {
                "<home>" => Some(match user {
                    Some(user) => user.win_home.as_str(),
                    None => self.home_dir.as_str(),
                }),
                "<winAppData>" => user.map(|user| user.win_app_data.as_str()),
                "<winLocalAppData>" => user.map(|user| user.win_local_app_data.as_str()),
                "<winLocalAppDataLow>" => user.map(|user| user.win_local_app_data_low.as_str()),
                "<winDocuments>" => user.map(|user| user.win_documents.as_str()),
                "<osUserName>" => user.map(|user| user.name.as_str()),
                "<winProgramData>" => Some(self.win_program_data.as_str()),
                "<winDir>" => Some(self.win_dir.as_str()),
                "<xdgData>" => Some(self.xdg_data.as_str()),
                "<xdgConfig>" => Some(self.xdg_config.as_str()),
                _ => None,
            };

            match replacement {
                Some(value) => out.push_str(value),
                None => out.push_str(token),
            }

            rest = &after[end + 1..];
        }

        out.push_str(rest);
        Cow::Owned(out)
    }
}

fn collect_root_candidates(drive_c: &Path) -> Vec<String> {
    let candidates = [
        drive_c
            .join("Program Files (x86)")
            .join("Ubisoft")
            .join("Ubisoft Game Launcher"),
        drive_c
            .join("Program Files (x86)")
            .join("Ubisoft")
            .join("Ubisoft Connect"),
        drive_c
            .join("Program Files")
            .join("Ubisoft")
            .join("Ubisoft Game Launcher"),
        drive_c
            .join("Program Files")
            .join("Ubisoft")
            .join("Ubisoft Connect"),
    ];

    let mut roots: Vec<String> = candidates
        .into_iter()
        .filter(|path| path.is_dir())
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

fn collect_base_expansion_roots(prefix: &Path, install_hint_root: Option<&Path>) -> Vec<PathBuf> {
    let drive_c = prefix.join("drive_c");
    let mut roots = vec![
        drive_c.join("Games"),
        drive_c.join("Program Files"),
        drive_c.join("Program Files (x86)"),
    ];

    if let Some(install_hint_root) = install_hint_root {
        roots.push(install_hint_root.to_path_buf());
    }

    roots.retain(|path| path.is_dir());
    roots.sort();
    roots.dedup();
    roots
}

fn collect_base_directories(base_expansion_roots: &[PathBuf]) -> Vec<BaseDirectory> {
    let mut directories = Vec::new();
    for root in base_expansion_roots {
        if let Some(name) = root.file_name().and_then(|name| name.to_str()) {
            directories.push(BaseDirectory {
                norm_name: normalize_name(name),
                path: root.clone(),
            });
        }

        for child in read_immediate_child_dirs(root) {
            if let Some(name) = child.file_name().and_then(|name| name.to_str()) {
                directories.push(BaseDirectory {
                    norm_name: normalize_name(name),
                    path: child,
                });
            }
        }
    }
    directories.sort_by(|left, right| left.path.cmp(&right.path));
    directories.dedup_by(|left, right| left.path == right.path);
    directories
}

fn load_windows_manifest() -> Result<&'static [WindowsGameEntry]> {
    let result = WINDOWS_MANIFEST.get_or_init(|| {
        let cached = manifest::ensure_cached().map_err(|err| err.to_string())?;
        let manifest_path = cached.path;

        let (stamp, manifest) = if let Some((stamp, manifest)) = cached.downloaded {
            (Some(stamp), manifest)
        } else {
            if let Some(entries) = cache::load(&manifest_path) {
                return Ok(entries);
            }

            // Only persist the derived cache if this revision is still current.
            let stamp = cache::source_stamp(&manifest_path);
            let manifest =
                manifest::read_manifest(&manifest_path).map_err(|err| err.to_string())?;
            (stamp, manifest)
        };
        let entries = build_windows_manifest(manifest);

        // A missing cache only costs time on the next run; never fail the scan
        // because the optimisation could not be persisted.
        let _ = cache::save_if_unchanged(&manifest_path, stamp, &entries);

        Ok(entries)
    });

    match result {
        Ok(entries) => Ok(entries.as_slice()),
        Err(err) => Err(anyhow::anyhow!("Failed to load Ludusavi manifest: {}", err)),
    }
}

pub fn build_windows_manifest(manifest: LudusaviManifest) -> Vec<WindowsGameEntry> {
    let mut entries = Vec::new();

    for (game_name, entry) in manifest {
        if entry.alias.is_some() || entry.files.is_empty() {
            continue;
        }

        let files: Vec<WindowsFileEntry> = entry
            .files
            .into_iter()
            .filter(|(pattern, file_entry)| is_windows_constraint(pattern, &file_entry.when))
            .map(|(pattern, file_entry)| WindowsFileEntry::new(pattern, file_entry.tags))
            .collect();

        if !files.is_empty() {
            let mut install_dirs = entry.install_dir.into_keys().collect::<Vec<_>>();
            install_dirs.sort();
            install_dirs.dedup();

            let norm_name = normalize_name(&game_name);
            let norm_install_dirs = install_dirs
                .iter()
                .map(|install_dir| normalize_name(install_dir))
                .collect();

            entries.push(WindowsGameEntry {
                game_name,
                norm_name,
                install_dirs,
                norm_install_dirs,
                files,
            });
        }
    }

    entries.sort_by(|a, b| a.game_name.cmp(&b.game_name));

    entries
}

fn pattern_uses_user_placeholders(pattern: &str) -> bool {
    pattern.contains("<home>")
        || pattern.contains("<winAppData>")
        || pattern.contains("<winLocalAppData>")
        || pattern.contains("<winLocalAppDataLow>")
        || pattern.contains("<winDocuments>")
        || pattern.contains("<osUserName>")
}

fn pattern_uses_static_placeholders(pattern: &str) -> bool {
    pattern.contains("<winProgramData>")
        || pattern.contains("<winDir>")
        || pattern.contains("<xdgData>")
        || pattern.contains("<xdgConfig>")
}

fn legacy_ubisoft_orbit_path(pattern: &str, win_program_data: &str) -> Option<String> {
    let normalized = pattern.replace('\\', "/");
    let token = "<root>/savegames/<storeUserId>/";
    let title_id = normalized
        .strip_prefix(token)
        .or_else(|| normalized.split_once(token).map(|(_, suffix)| suffix))?
        .split('/')
        .next()
        .filter(|value| !value.is_empty())?;

    Some(
        PathBuf::from(win_program_data)
            .join("Orbit")
            .join(title_id)
            .display()
            .to_string(),
    )
}

fn normalize_name(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

/// Match two already-normalized names.
fn names_match_normalized(left: &str, right: &str) -> bool {
    if left.is_empty() || right.is_empty() {
        return false;
    }

    if left == right {
        return true;
    }

    let (shorter, longer) = if left.len() <= right.len() {
        (left, right)
    } else {
        (right, left)
    };

    shorter.len() >= 6 && longer.starts_with(shorter)
}

#[cfg(test)]
fn names_match_manifest_hint(left: &str, right: &str) -> bool {
    names_match_normalized(&normalize_name(left), &normalize_name(right))
}

fn candidate_base_paths_for_entry(
    entry: &WindowsGameEntry,
    ctx: &WinePrefixContext,
) -> Vec<String> {
    let mut candidates = Vec::new();

    for root in &ctx.base_expansion_roots {
        for install_dir in &entry.install_dirs {
            let exact = root.join(install_dir);
            if ctx.dir_exists(&exact) {
                candidates.push(exact);
            }
        }
    }

    for base_dir in &ctx.base_directories {
        if directory_matches_entry(base_dir, entry) {
            candidates.push(base_dir.path.clone());
        }
    }

    candidates.sort();
    candidates.dedup();
    candidates
        .into_iter()
        .map(|path| path.to_string_lossy().to_string())
        .collect()
}

fn directory_matches_entry(directory: &BaseDirectory, entry: &WindowsGameEntry) -> bool {
    names_match_normalized(&directory.norm_name, &entry.norm_name)
        || entry
            .norm_install_dirs
            .iter()
            .any(|install_dir| names_match_normalized(&directory.norm_name, install_dir))
}

fn entry_matches_install_hints(
    entry: &WindowsGameEntry,
    base_directories: &[BaseDirectory],
) -> bool {
    if base_directories.is_empty() {
        return false;
    }

    base_directories
        .iter()
        .any(|directory| directory_matches_entry(directory, entry))
}

fn read_immediate_child_dirs(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_type()
                .ok()
                .filter(|file_type| file_type.is_dir())
                .map(|_| entry.path())
        })
        .collect()
}

/// Check if a file constraint is Windows-relevant
fn is_windows_constraint(pattern: &str, constraints: &[FileConstraint]) -> bool {
    if constraints.is_empty() {
        return looks_windows_pattern(pattern);
    }

    let mut saw_unspecified_os = false;

    for constraint in constraints {
        match constraint.os.as_deref().map(str::to_ascii_lowercase) {
            Some(os) if os == "windows" || os == "win" => return true,
            Some(_) => {}
            None => saw_unspecified_os = true,
        }
    }

    saw_unspecified_os && looks_windows_pattern(pattern)
}

fn looks_windows_pattern(pattern: &str) -> bool {
    let lower = pattern.to_ascii_lowercase();

    lower.contains("<base>")
        || lower.contains("<root>")
        || lower.contains("<home>")
        || lower.contains("<osusername>")
        || lower.contains("<winappdata>")
        || lower.contains("<winlocalappdata>")
        || lower.contains("<winlocalappdatalow>")
        || lower.contains("<windocuments>")
        || lower.contains("<winprogramdata>")
        || lower.contains("<windir>")
        || lower.starts_with("c:/")
        || lower.starts_with("c:\\")
}

/// FNV-1a based hasher for the existence cache.
///
/// The default SipHash is overkill for short-lived path lookups and showed up
/// as a measurable share of scan CPU.
#[derive(Clone, Copy)]
struct PathHasher {
    hash: u64,
}

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

impl Default for PathHasher {
    fn default() -> Self {
        Self {
            hash: FNV_OFFSET_BASIS,
        }
    }
}

impl std::hash::Hasher for PathHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.hash ^= u64::from(byte);
            self.hash = self.hash.wrapping_mul(FNV_PRIME);
        }
    }

    fn finish(&self) -> u64 {
        self.hash
    }
}

type PathHasherBuilder = std::hash::BuildHasherDefault<PathHasher>;

#[derive(Default)]
struct PathExistenceCache {
    entries: std::collections::HashMap<std::path::PathBuf, bool, PathHasherBuilder>,
    glob_entries: std::collections::HashMap<String, Vec<std::path::PathBuf>, PathHasherBuilder>,
}

impl PathExistenceCache {
    fn matching_paths(&mut self, pattern: &str) -> Vec<std::path::PathBuf> {
        if has_glob_syntax(pattern) {
            return self.glob_paths(pattern);
        }

        let path = std::path::PathBuf::from(pattern);
        if self.exists_path(&path) {
            vec![path]
        } else {
            Vec::new()
        }
    }

    fn exists_path(&mut self, path: &Path) -> bool {
        if path.as_os_str().is_empty() {
            return false;
        }

        if let Some(&exists) = self.entries.get(path) {
            return exists;
        }

        let mut unresolved = Vec::new();
        let mut current = Some(path);

        while let Some(candidate) = current {
            if let Some(&exists) = self.entries.get(candidate) {
                if exists {
                    break;
                }

                for unresolved_path in unresolved {
                    self.entries.insert(unresolved_path, false);
                }
                return false;
            }

            unresolved.push(candidate.to_path_buf());
            current = candidate.parent();
        }

        for (index, candidate) in unresolved.iter().enumerate().rev() {
            let exists = candidate.exists();
            self.entries.insert(candidate.clone(), exists);

            if !exists {
                for descendant in unresolved.iter().take(index) {
                    self.entries.insert(descendant.clone(), false);
                }
                return false;
            }
        }

        let path_exists = path.exists();
        self.entries.insert(path.to_path_buf(), path_exists);
        path_exists
    }

    fn glob_paths(&mut self, pattern: &str) -> Vec<std::path::PathBuf> {
        if let Some(paths) = self.glob_entries.get(pattern) {
            return paths.clone();
        }

        let probe_path = normalize_probe_path(pattern);
        if !self.exists_path(&probe_path) {
            self.glob_entries.insert(pattern.to_string(), Vec::new());
            return Vec::new();
        }

        let mut matches = glob(pattern)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
            .collect::<Vec<_>>();
        matches.sort();
        matches.dedup();
        self.glob_entries
            .insert(pattern.to_string(), matches.clone());
        matches
    }
}

fn has_glob_syntax(pattern: &str) -> bool {
    pattern.contains('*') || pattern.contains('?') || pattern.contains('[')
}

fn normalize_probe_path(pattern: &str) -> std::path::PathBuf {
    if pattern.contains('*') || pattern.contains('?') {
        let base = extract_base_path(pattern);
        return std::path::PathBuf::from(base);
    }

    std::path::PathBuf::from(pattern)
}

/// Extract the base (non-glob) portion of a path pattern
fn extract_base_path(pattern: &str) -> String {
    let glob_chars = ['*', '?'];
    let mut result = pattern.to_string();

    for &ch in &glob_chars {
        if let Some(pos) = result.find(ch) {
            result.truncate(pos);
            break;
        }
    }

    while result.ends_with('/') || result.ends_with('\\') {
        result.pop();
    }

    result
}

/// Scan a wine prefix for Ludusavi-compatible save games, streaming results per game.
///
/// Each invocation of `on_game` receives all saves discovered for one game entry
/// from the Ludusavi manifest.
///
/// When `focus_manifest_entries` is true, only scan manifest entries whose install dirs
/// match install hint roots. Falls back to all entries if no matches are found.
///
/// When `name_filter` is set it is a hard filter: entries that do not match are
/// never expanded, and an empty result is not widened to the full manifest.
pub fn stream_wine_prefix_saves<F>(options: WinePrefixScanOptions<'_>, on_game: F) -> Result<()>
where
    F: FnMut(Vec<DiscoveredWineSave>) -> Result<()>,
{
    let manifest = load_windows_manifest()?;
    scan_manifest(manifest, options, on_game)
}

/// Scan a manifest slice. Split out from [`stream_wine_prefix_saves`] so the
/// selection rules can be tested without touching the on-disk manifest.
fn scan_manifest<F>(
    manifest: &[WindowsGameEntry],
    options: WinePrefixScanOptions<'_>,
    mut on_game: F,
) -> Result<()>
where
    F: FnMut(Vec<DiscoveredWineSave>) -> Result<()>,
{
    let ctx = WinePrefixContext::new(options);
    let mut path_cache = PathExistenceCache::default();

    let entries: Vec<&WindowsGameEntry> = if let Some(filter) = options.name_filter {
        manifest
            .iter()
            .filter(|entry| filter(&entry.game_name))
            .collect()
    } else if options.focus_manifest_entries {
        let focused: Vec<&WindowsGameEntry> = manifest
            .iter()
            .filter(|entry| entry_matches_install_hints(entry, &ctx.base_directories))
            .collect();
        if focused.is_empty() {
            manifest.iter().collect()
        } else {
            focused
        }
    } else {
        manifest.iter().collect()
    };

    for entry in entries {
        let mut game_results = Vec::new();
        // Derived once per game, and only if a `<base>` pattern is reached.
        let base_candidates: OnceCell<Vec<String>> = OnceCell::new();

        for file in &entry.files {
            for expanded_path in ctx.expand_paths(entry, file, &base_candidates) {
                for matched_path in path_cache.matching_paths(&expanded_path) {
                    game_results.push(DiscoveredWineSave::new(
                        entry.game_name.clone(),
                        matched_path.to_string_lossy().to_string(),
                        file.tags.clone(),
                        file.has_store_user_id,
                    ));
                }
            }
        }

        if game_results.is_empty() {
            continue;
        }

        game_results.sort_by(|a, b| a.save_path.cmp(&b.save_path));
        game_results.dedup_by(|a, b| a.save_path == b.save_path);
        on_game(game_results)?;
    }

    Ok(())
}

/// Filter the manifest once for the whole batch of fallback prefixes.
pub(crate) fn collect_matching_prefix_saves(
    prefixes: &[PathBuf],
    matches: impl Fn(&str) -> bool,
) -> Result<Vec<(PathBuf, Vec<DiscoveredWineSave>)>> {
    let entries: Vec<_> = load_windows_manifest()?
        .iter()
        .filter(|entry| matches(&entry.game_name))
        .cloned()
        .collect();
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    crate::common::parallel::map_ordered(prefixes, |prefix| {
        let mut saves = Vec::new();
        scan_manifest(&entries, WinePrefixScanOptions::new(prefix), |group| {
            if let Some(save) = choose_primary_save(group) {
                saves.push(save);
            }
            Ok(())
        })?;
        Ok((prefix.clone(), saves))
    })
    .into_iter()
    .collect()
}

/// Collect the primary save per game from a wine prefix into a Vec.
pub fn collect_primary_wine_prefix_saves(prefix: &Path) -> Vec<DiscoveredWineSave> {
    collect_primary_wine_prefix_saves_with(WinePrefixScanOptions::new(prefix))
}

/// Collect the primary save per game for an arbitrary scan configuration.
pub fn collect_primary_wine_prefix_saves_with(
    options: WinePrefixScanOptions<'_>,
) -> Vec<DiscoveredWineSave> {
    let mut results = Vec::new();
    let _ = stream_wine_prefix_saves(options, |game_saves| {
        if let Some(primary) = choose_primary_save(game_saves) {
            results.push(primary);
        }
        Ok(())
    });
    results
}

/// Collect all saves from a wine prefix into a sorted, deduplicated Vec.
pub fn collect_wine_prefix_saves(prefix: &Path) -> Result<Vec<DiscoveredWineSave>> {
    let mut results = Vec::new();
    stream_wine_prefix_saves(WinePrefixScanOptions::new(prefix), |game_saves| {
        results.extend(game_saves);
        Ok(())
    })?;

    results.sort_by(|a, b| {
        a.game_name
            .cmp(&b.game_name)
            .then_with(|| a.save_path.cmp(&b.save_path))
    });
    results.dedup_by(|a, b| a.game_name == b.game_name && a.save_path == b.save_path);

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use crate::game::platforms::ludusavi::choose_primary_save;

    use crate::game::platforms::ludusavi::types::{FileEntry, GameEntry};

    fn empty_game_entry(files: HashMap<String, FileEntry>) -> GameEntry {
        GameEntry {
            files,
            alias: None,
            install_dir: HashMap::new(),
        }
    }

    fn test_windows_game(pattern: &str, install_dirs: &[&str]) -> WindowsGameEntry {
        test_windows_game_named("Test Game", pattern, install_dirs)
    }

    fn test_windows_game_named(
        game_name: &str,
        pattern: &str,
        install_dirs: &[&str],
    ) -> WindowsGameEntry {
        let game_name = game_name.to_string();
        let install_dirs: Vec<String> = install_dirs.iter().map(|dir| (*dir).to_string()).collect();
        WindowsGameEntry {
            norm_name: normalize_name(&game_name),
            norm_install_dirs: install_dirs
                .iter()
                .map(|install_dir| normalize_name(install_dir))
                .collect(),
            game_name,
            install_dirs,
            files: vec![WindowsFileEntry::new(
                pattern.to_string(),
                vec!["save".to_string()],
            )],
        }
    }

    fn test_context(prefix: &Path) -> WinePrefixContext {
        WinePrefixContext::new(WinePrefixScanOptions::new(prefix))
    }

    fn expand(ctx: &WinePrefixContext, game: &WindowsGameEntry) -> Vec<String> {
        let base_candidates = OnceCell::new();
        ctx.expand_paths(game, &game.files[0], &base_candidates)
    }

    #[test]
    fn build_windows_manifest_filters_aliases_and_non_windows_entries() {
        let mut manifest = HashMap::new();
        manifest.insert(
            "Keep Me".to_string(),
            empty_game_entry(HashMap::from([
                (
                    "<winDocuments>/Keep".to_string(),
                    FileEntry {
                        tags: vec!["save".to_string()],
                        when: vec![FileConstraint {
                            os: Some("windows".to_string()),
                        }],
                    },
                ),
                (
                    "/tmp/linux".to_string(),
                    FileEntry {
                        tags: vec![],
                        when: vec![FileConstraint {
                            os: Some("linux".to_string()),
                        }],
                    },
                ),
            ])),
        );
        manifest.insert(
            "Alias".to_string(),
            GameEntry {
                alias: Some("Other".to_string()),
                files: HashMap::new(),
                install_dir: HashMap::new(),
            },
        );

        let filtered = build_windows_manifest(manifest);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].game_name, "Keep Me");
        assert_eq!(filtered[0].norm_name, "keepme");
        assert_eq!(filtered[0].files.len(), 1);
        assert!(filtered[0].files[0].needs_user);
    }

    #[test]
    fn build_windows_manifest_keeps_store_only_base_patterns() -> anyhow::Result<()> {
        let manifest = serde_yaml::from_str(
            r#"
Black Mesa:
  files:
    <base>/bms/save:
      tags: [save]
      when:
        - store: steam
"#,
        )?;
        let filtered = build_windows_manifest(manifest);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].game_name, "Black Mesa");
        assert_eq!(filtered[0].files.len(), 1);
        assert!(filtered[0].files[0].has_base);
        Ok(())
    }

    #[test]
    fn context_expands_without_recomputing_global_paths() {
        let prefix = tempfile::tempdir().unwrap();
        let user_root = prefix
            .path()
            .join("drive_c")
            .join("users")
            .join("steamuser");
        std::fs::create_dir_all(&user_root).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<home>/foo/<xdgConfig>", &[]);

        let expanded = expand(&ctx, &game);
        assert_eq!(expanded.len(), 1);
        assert!(expanded[0].contains("/foo/"));
    }

    #[test]
    fn home_placeholder_uses_wine_user_home() {
        let prefix = tempfile::tempdir().unwrap();
        let user_root = prefix
            .path()
            .join("drive_c")
            .join("users")
            .join("steamuser");
        std::fs::create_dir_all(&user_root).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<home>/AppData/LocalLow/Game", &[]);

        let expanded = expand(&ctx, &game);
        assert_eq!(expanded.len(), 1);
        assert_eq!(
            expanded[0],
            user_root
                .join("AppData")
                .join("LocalLow")
                .join("Game")
                .display()
                .to_string()
        );
    }

    #[test]
    fn unknown_placeholders_are_preserved() {
        let prefix = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(prefix.path().join("drive_c")).unwrap();

        let ctx = test_context(prefix.path());

        assert_eq!(
            ctx.substitute_placeholders("<mystery>/foo", None),
            "<mystery>/foo"
        );
        assert_eq!(
            ctx.substitute_placeholders("<base>/foo", None),
            "<base>/foo"
        );
        assert_eq!(
            ctx.substitute_placeholders("<root>/savegames/<storeUserId>/1", None),
            "<root>/savegames/<storeUserId>/1"
        );
    }

    #[test]
    fn unterminated_placeholder_is_preserved() {
        let prefix = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(prefix.path().join("drive_c")).unwrap();

        let ctx = test_context(prefix.path());

        assert_eq!(ctx.substitute_placeholders("<home", None), "<home");
        assert_eq!(ctx.substitute_placeholders("foo/<", None), "foo/<");
    }

    #[test]
    fn literal_patterns_are_not_rewritten() {
        let prefix = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(prefix.path().join("drive_c")).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("C:/Saves/Game", &[]);

        assert!(game.files[0].is_literal());
        assert_eq!(expand(&ctx, &game), vec!["C:/Saves/Game"]);
    }

    #[test]
    fn store_user_id_expands_to_direct_children_only() {
        let prefix = tempfile::tempdir().unwrap();
        let local_app_data = prefix
            .path()
            .join("drive_c")
            .join("users")
            .join("benjamin")
            .join("AppData")
            .join("Local")
            .join("Remedy")
            .join("AlanWake2");
        std::fs::create_dir_all(local_app_data.join("12345678901234567")).unwrap();
        std::fs::create_dir_all(local_app_data.join("f4ad40790de54fef9a1c7ea48bd13b12")).unwrap();
        std::fs::create_dir_all(local_app_data.join("cache")).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<winLocalAppData>/Remedy/AlanWake2/<storeUserId>", &[]);

        let expanded = expand(&ctx, &game);

        assert_eq!(
            expanded,
            vec![format!("{}/{}", local_app_data.display(), "*")]
        );
    }

    #[test]
    fn root_placeholder_expands_to_known_ubisoft_launcher_roots() {
        let prefix = tempfile::tempdir().unwrap();
        let ubisoft_root = prefix
            .path()
            .join("drive_c")
            .join("Program Files (x86)")
            .join("Ubisoft")
            .join("Ubisoft Game Launcher");
        std::fs::create_dir_all(&ubisoft_root).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<root>/savegames/<storeUserId>/857", &[]);

        let expanded = expand(&ctx, &game);

        assert_eq!(
            expanded,
            vec![
                format!("{}/savegames/*/857", ubisoft_root.display()),
                prefix
                    .path()
                    .join("drive_c")
                    .join("ProgramData")
                    .join("Orbit")
                    .join("857")
                    .display()
                    .to_string(),
            ]
        );
    }

    #[test]
    fn root_placeholder_also_expands_legacy_ubisoft_orbit_saves() {
        let prefix = tempfile::tempdir().unwrap();
        let program_data = prefix.path().join("drive_c").join("ProgramData");
        std::fs::create_dir_all(program_data.join("Orbit").join("46")).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<root>/savegames/<storeUserId>/46", &[]);

        let expanded = expand(&ctx, &game);

        assert_eq!(
            expanded,
            vec![program_data.join("Orbit").join("46").display().to_string()]
        );
    }

    #[test]
    fn root_placeholder_keeps_launcher_and_legacy_ubisoft_candidates() {
        let prefix = tempfile::tempdir().unwrap();
        let drive_c = prefix.path().join("drive_c");
        let ubisoft_root = drive_c
            .join("Program Files (x86)")
            .join("Ubisoft")
            .join("Ubisoft Game Launcher");
        let orbit_root = drive_c.join("ProgramData").join("Orbit").join("46");
        std::fs::create_dir_all(&ubisoft_root).unwrap();
        std::fs::create_dir_all(&orbit_root).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<root>/savegames/<storeUserId>/46", &[]);

        let expanded = expand(&ctx, &game);

        assert_eq!(
            expanded,
            vec![
                drive_c
                    .join("Program Files (x86)")
                    .join("Ubisoft")
                    .join("Ubisoft Game Launcher")
                    .join("savegames")
                    .join("*")
                    .join("46")
                    .display()
                    .to_string(),
                orbit_root.display().to_string(),
            ]
        );
    }

    #[test]
    fn base_placeholder_expands_to_child_install_directories() {
        let prefix = tempfile::tempdir().unwrap();
        let games_dir = prefix.path().join("drive_c").join("Games");
        let black_mesa_dir = games_dir.join("Black Mesa Definitive Edition");
        std::fs::create_dir_all(black_mesa_dir.join("bms").join("save")).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<base>/bms/save", &["Black Mesa"]);

        let expanded = expand(&ctx, &game);
        assert!(
            expanded.contains(
                &black_mesa_dir
                    .join("bms")
                    .join("save")
                    .display()
                    .to_string()
            )
        );
    }

    #[test]
    fn base_candidates_are_computed_once_per_game() {
        let prefix = tempfile::tempdir().unwrap();
        let games_dir = prefix.path().join("drive_c").join("Games");
        let install = games_dir.join("Black Mesa Definitive Edition");
        std::fs::create_dir_all(install.join("save")).unwrap();

        let ctx = test_context(prefix.path());
        let mut game = test_windows_game("<base>/save", &["Black Mesa"]);
        game.files
            .push(WindowsFileEntry::new("<base>/config".to_string(), vec![]));

        let base_candidates = OnceCell::new();
        let first = ctx.expand_paths(&game, &game.files[0], &base_candidates);
        let stats_after_first = ctx.dir_exists.borrow().len();
        let second = ctx.expand_paths(&game, &game.files[1], &base_candidates);

        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        assert!(base_candidates.get().is_some());
        assert_eq!(ctx.dir_exists.borrow().len(), stats_after_first);
    }

    #[test]
    fn patterns_without_base_do_not_discover_install_dirs() {
        let prefix = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(prefix.path().join("drive_c").join("Games")).unwrap();

        let ctx = test_context(prefix.path());
        let game = test_windows_game("<home>/SaveData", &["Some Install Dir"]);

        let base_candidates = OnceCell::new();
        let _ = ctx.expand_paths(&game, &game.files[0], &base_candidates);

        assert!(base_candidates.get().is_none());
        assert!(ctx.dir_exists.borrow().is_empty());
    }

    #[test]
    fn install_hint_root_can_be_exact_install_directory() {
        let prefix = tempfile::tempdir().unwrap();
        let install_dir = prefix
            .path()
            .join("drive_c")
            .join("Games")
            .join("Black Mesa Definitive Edition");
        std::fs::create_dir_all(install_dir.join("bms").join("save")).unwrap();

        let ctx = WinePrefixContext::new(
            WinePrefixScanOptions::new(prefix.path()).with_install_hint_root(&install_dir),
        );
        let game = test_windows_game("<base>/bms/save", &["Black Mesa"]);

        let expanded = expand(&ctx, &game);

        assert_eq!(
            expanded,
            vec![install_dir.join("bms").join("save").display().to_string()]
        );
    }

    #[test]
    fn broad_parent_directory_is_not_an_install_hint_by_default() {
        let root = tempfile::tempdir().unwrap();
        let prefix = root.path().join("riftapart");
        std::fs::create_dir_all(prefix.join("drive_c")).unwrap();
        let sibling = root.path().join("Ratchet & Clank - Rift Apart");
        std::fs::create_dir_all(sibling.join("save")).unwrap();

        let ctx = WinePrefixContext::new(WinePrefixScanOptions::new(&prefix));
        let game = test_windows_game("<base>/save", &["Ratchet & Clank - Rift Apart"]);

        let expanded = expand(&ctx, &game);

        assert!(expanded.is_empty());
    }

    #[test]
    fn manifest_hint_name_match_accepts_prefix_expansions() {
        assert!(names_match_manifest_hint(
            "Black Mesa Definitive Edition",
            "Black Mesa"
        ));
    }

    #[test]
    fn manifest_hint_name_match_rejects_substring_noise() {
        assert!(!names_match_manifest_hint("Files", "Some Files Game"));
        assert!(!names_match_manifest_hint("Mesa", "Black Mesa"));
        assert!(!names_match_manifest_hint(
            "riftapart",
            "Ratchet & Clank: Rift Apart"
        ));
    }

    #[test]
    fn globbed_store_user_id_matches_actual_children() {
        let temp = tempfile::tempdir().unwrap();
        let aw2_root = temp.path().join("AlanWake2");
        let profile_dir = aw2_root.join("f4ad40790de54fef9a1c7ea48bd13b12");
        let cache_dir = aw2_root.join("cache");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();

        let mut cache = PathExistenceCache::default();
        let matches = cache.matching_paths(&format!("{}/{}", aw2_root.display(), "*"));

        assert!(matches.contains(&profile_dir));
        assert!(matches.contains(&cache_dir));
    }

    #[test]
    fn name_filter_restricts_the_manifest_without_fallback() {
        let prefix = tempfile::tempdir().unwrap();
        let docs = prefix
            .path()
            .join("drive_c")
            .join("users")
            .join("benjamin")
            .join("Documents");
        std::fs::create_dir_all(docs.join("Terraria")).unwrap();

        let filter = |name: &str| name == "Terraria";
        let options = WinePrefixScanOptions::new(prefix.path()).with_name_filter(&filter);

        let ctx = WinePrefixContext::new(options);
        assert_eq!(ctx.users.len(), 1);
        // The filter itself is applied inside stream_wine_prefix_saves, but the
        // option must survive the builder.
        assert!(options.name_filter.is_some());

        // A filter that matches nothing must not widen to the full manifest.
        let none = |_: &str| false;
        let empty = WinePrefixScanOptions::new(prefix.path()).with_name_filter(&none);
        assert!(empty.name_filter.is_some());
        assert!(!empty.focus_manifest_entries);
    }

    #[test]
    fn name_filter_selects_the_same_saves_as_post_filtering() {
        let prefix = tempfile::tempdir().unwrap();
        let docs = prefix
            .path()
            .join("drive_c")
            .join("users")
            .join("tester")
            .join("Documents");
        std::fs::create_dir_all(docs.join("Alpha").join("Save")).unwrap();
        std::fs::create_dir_all(docs.join("Beta").join("Save")).unwrap();

        let manifest = vec![
            test_windows_game_named("Alpha", "<winDocuments>/Alpha/Save", &[]),
            test_windows_game_named("Beta", "<winDocuments>/Beta/Save", &[]),
        ];

        let mut unfiltered: Vec<DiscoveredWineSave> = Vec::new();
        scan_manifest(
            &manifest,
            WinePrefixScanOptions::new(prefix.path()),
            |saves| {
                unfiltered.extend(saves);
                Ok(())
            },
        )
        .unwrap();

        let mut filtered: Vec<DiscoveredWineSave> = Vec::new();
        let only_alpha = |name: &str| name == "Alpha";
        scan_manifest(
            &manifest,
            WinePrefixScanOptions::new(prefix.path()).with_name_filter(&only_alpha),
            |saves| {
                filtered.extend(saves);
                Ok(())
            },
        )
        .unwrap();

        let expected: Vec<DiscoveredWineSave> = unfiltered
            .into_iter()
            .filter(|save| save.game_name == "Alpha")
            .collect();

        assert_eq!(filtered.len(), expected.len());
        assert_eq!(
            filtered
                .iter()
                .map(|save| save.save_path.as_str())
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|save| save.save_path.as_str())
                .collect::<Vec<_>>()
        );
        assert!(filtered.iter().all(|save| save.game_name == "Alpha"));
    }

    #[test]
    fn choose_primary_save_prefers_save_directory_over_config_file() {
        let temp = tempfile::tempdir().unwrap();
        let game_root = temp.path().join("AlanWake2");
        let save_dir = game_root.join("profile-a");
        let config_file = game_root.join("renderer.ini");
        std::fs::create_dir_all(&save_dir).unwrap();
        std::fs::write(save_dir.join("slot.dat"), "save").unwrap();
        std::fs::write(&config_file, "quality=high").unwrap();

        let selected = choose_primary_save(vec![
            DiscoveredWineSave::new(
                "Alan Wake II".to_string(),
                config_file.display().to_string(),
                vec!["config".to_string()],
                false,
            ),
            DiscoveredWineSave::new(
                "Alan Wake II".to_string(),
                save_dir.display().to_string(),
                vec!["save".to_string()],
                true,
            ),
        ])
        .unwrap();

        assert_eq!(selected.save_path, save_dir.display().to_string());
    }

    #[test]
    fn choose_primary_save_prefers_store_user_id_over_cache_directory() {
        let temp = tempfile::tempdir().unwrap();
        let game_root = temp.path().join("AlanWake2");
        let profile_dir = game_root.join("f4ad40790de54fef9a1c7ea48bd13b12");
        let cache_dir = game_root.join("cache");
        std::fs::create_dir_all(&profile_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();
        std::fs::write(profile_dir.join("slot.dat"), "save").unwrap();
        std::fs::write(cache_dir.join("cache.bin"), "cache").unwrap();

        let selected = choose_primary_save(vec![
            DiscoveredWineSave::new(
                "Alan Wake II".to_string(),
                cache_dir.display().to_string(),
                vec!["save".to_string()],
                true,
            ),
            DiscoveredWineSave::new(
                "Alan Wake II".to_string(),
                profile_dir.display().to_string(),
                vec!["save".to_string()],
                true,
            ),
        ])
        .unwrap();

        assert_eq!(selected.save_path, profile_dir.display().to_string());
    }

    #[test]
    fn normalize_probe_path_uses_non_glob_base() {
        let path = normalize_probe_path("/tmp/foo/bar/*.sav");
        assert_eq!(path, Path::new("/tmp/foo/bar"));
    }

    #[test]
    fn missing_ancestor_marks_descendants_missing() {
        let temp = tempfile::tempdir().unwrap();
        let missing_parent = temp.path().join("missing");
        let descendant = missing_parent.join("child").join("save.dat");

        let mut cache = PathExistenceCache::default();
        assert!(!cache.exists_path(&descendant));
        assert_eq!(cache.entries.get(&missing_parent), Some(&false));
        assert_eq!(cache.entries.get(&descendant), Some(&false));
    }

    #[test]
    fn existing_ancestor_allows_descendant_probe() {
        let temp = tempfile::tempdir().unwrap();
        let existing_parent = temp.path().join("existing");
        let missing_child = existing_parent.join("child").join("save.dat");
        std::fs::create_dir_all(&existing_parent).unwrap();

        let mut cache = PathExistenceCache::default();
        assert!(!cache.exists_path(&missing_child));
        assert_eq!(cache.entries.get(&existing_parent), Some(&true));
        assert_eq!(cache.entries.get(&missing_child), Some(&false));
    }

    #[test]
    fn cached_existing_ancestor_does_not_make_missing_descendant_exist() {
        let temp = tempfile::tempdir().unwrap();
        let existing_parent = temp.path().join("existing");
        let missing_child = existing_parent.join("child").join("save.dat");
        std::fs::create_dir_all(&existing_parent).unwrap();

        let mut cache = PathExistenceCache::default();
        assert!(cache.exists_path(&existing_parent));
        assert!(!cache.exists_path(&missing_child));
        assert_eq!(cache.entries.get(&existing_parent), Some(&true));
        assert_eq!(cache.entries.get(&missing_child), Some(&false));
    }
}
