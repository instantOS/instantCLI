//! Binary cache of the preprocessed Windows manifest.
//!
//! Parsing the ~17 MB upstream YAML with `serde_yaml` costs roughly 0.7 s of
//! CPU and 300+ MiB of transient memory, because `serde_yaml` buffers every
//! event of the document before deserialising. The scanner only needs a small
//! filtered projection of that data, so it is persisted in a compact binary
//! form and reloaded in milliseconds.
//!
//! The cache is validated against the source manifest's length and
//! modification time. Any mismatch (or a corrupt file) simply rebuilds it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::scanner::WindowsGameEntry;

/// Bump whenever [`WindowsGameEntry`] / [`WindowsFileEntry`] change shape.
pub const CACHE_FORMAT_VERSION: u32 = 1;

const CACHE_FILE: &str = "ludusavi-manifest.windows.bin";

/// Guard against loading a garbage or hostile file into memory.
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct WindowsManifestCache {
    version: u32,
    source_len: u64,
    source_mtime_ns: u128,
    entries: Vec<WindowsGameEntry>,
}

/// Identity of the raw manifest a cache was built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceStamp {
    pub(super) len: u64,
    pub(super) mtime_ns: u128,
}

/// Stat the raw manifest so a cache can be tied to this exact revision.
pub fn source_stamp(manifest_path: &Path) -> Option<SourceStamp> {
    let metadata = fs::metadata(manifest_path).ok()?;
    let modified = metadata.modified().ok()?;
    let mtime_ns = modified.duration_since(UNIX_EPOCH).ok()?.as_nanos();

    Some(SourceStamp {
        len: metadata.len(),
        mtime_ns,
    })
}

/// Path of the binary cache that belongs to a raw manifest file.
pub fn windows_cache_path(manifest_path: &Path) -> PathBuf {
    manifest_path.with_file_name(CACHE_FILE)
}

/// Load the preprocessed manifest if the cache matches the raw manifest.
pub fn load(manifest_path: &Path) -> Option<Vec<WindowsGameEntry>> {
    let stamp = source_stamp(manifest_path)?;
    let path = windows_cache_path(manifest_path);

    let metadata = fs::metadata(&path).ok()?;
    if metadata.len() > MAX_CACHE_BYTES {
        return None;
    }

    let bytes = fs::read(&path).ok()?;
    // Bound the decoder so a corrupt or hostile cache can only fail, not
    // allocate unbounded memory. The real cache decodes to ~20 MiB.
    let config = bincode::config::standard().with_limit::<{ 64 * 1024 * 1024 }>();
    let (cache, consumed): (WindowsManifestCache, usize) =
        bincode::serde::decode_from_slice(&bytes, config).ok()?;

    if consumed != bytes.len()
        || cache.version != CACHE_FORMAT_VERSION
        || cache.source_len != stamp.len
        || cache.source_mtime_ns != stamp.mtime_ns
    {
        return None;
    }

    Some(cache.entries)
}

/// Persist the cache only if the raw manifest still matches `expected`.
///
/// Parsing takes long enough that the manifest can be replaced while a scan is
/// running. Writing the freshly parsed entries under the new file's stamp would
/// then poison the cache with stale data, so skip the write in that case.
pub fn save_if_unchanged(
    manifest_path: &Path,
    expected: Option<SourceStamp>,
    entries: &[WindowsGameEntry],
) -> Result<()> {
    let Some(expected) = expected else {
        return Ok(());
    };

    if source_stamp(manifest_path) != Some(expected) {
        return Ok(());
    }

    save_with_stamp(manifest_path, expected, entries)
}

fn save_with_stamp(
    manifest_path: &Path,
    stamp: SourceStamp,
    entries: &[WindowsGameEntry],
) -> Result<()> {
    let cache = WindowsManifestCache {
        version: CACHE_FORMAT_VERSION,
        source_len: stamp.len,
        source_mtime_ns: stamp.mtime_ns,
        entries: entries.to_vec(),
    };

    let bytes = bincode::serde::encode_to_vec(&cache, bincode::config::standard())
        .context("Failed to encode the Ludusavi manifest cache")?;

    let path = windows_cache_path(manifest_path);
    let parent = path
        .parent()
        .context("Manifest cache path has no parent directory")?;

    // Write through a temp file so a concurrent reader (or a crash) never sees
    // a partially written cache.
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).context("Failed to create manifest cache")?;
    temp.write_all(&bytes)
        .context("Failed to write the Ludusavi manifest cache")?;
    temp.flush()
        .context("Failed to flush the Ludusavi manifest cache")?;
    temp.persist(path)
        .map_err(|err| err.error)
        .context("Failed to store the Ludusavi manifest cache")?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> WindowsGameEntry {
        WindowsGameEntry {
            game_name: name.to_string(),
            norm_name: name.to_ascii_lowercase(),
            install_dirs: vec!["Install".to_string()],
            norm_install_dirs: vec!["install".to_string()],
            files: vec![super::super::scanner::WindowsFileEntry {
                pattern: "<base>/saves".to_string(),
                tags: vec!["save".to_string()],
                needs_user: false,
                has_store_user_id: false,
                has_root: false,
                has_base: true,
                has_static: false,
            }],
        }
    }

    #[test]
    fn roundtrips_entries() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("manifest.yaml");
        fs::write(&manifest, "raw").unwrap();

        let entries = vec![entry("Alpha"), entry("Beta")];
        let stamp = source_stamp(&manifest);
        save_if_unchanged(&manifest, stamp, &entries).unwrap();

        let loaded = load(&manifest).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].game_name, "Alpha");
        assert_eq!(loaded[1].files[0].pattern, "<base>/saves");
    }

    #[test]
    fn invalidates_when_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("manifest.yaml");
        fs::write(&manifest, "raw").unwrap();
        let stamp = source_stamp(&manifest);
        save_if_unchanged(&manifest, stamp, &[entry("Alpha")]).unwrap();

        // Different length and mtime.
        fs::write(&manifest, "raw but longer").unwrap();
        assert!(load(&manifest).is_none());
    }

    #[test]
    fn ignores_corrupt_cache() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("manifest.yaml");
        fs::write(&manifest, "raw").unwrap();

        let cache = windows_cache_path(&manifest);
        fs::write(&cache, b"not bincode").unwrap();

        assert!(load(&manifest).is_none());
    }
}
