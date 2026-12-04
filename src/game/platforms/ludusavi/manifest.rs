//! Ludusavi manifest download and caching
//!
//! The raw YAML manifest is cached on disk and revalidated against the
//! upstream ETag at most once per [`MANIFEST_MAX_AGE`]. Everything that scans
//! prefixes works from a derived binary cache (see [`super::cache`]), so the
//! expensive YAML parse only runs when the upstream data actually changes.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use indicatif::{ProgressBar, ProgressStyle};

use super::cache::{SourceStamp, source_stamp};
use super::types::LudusaviManifest;

const MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/master/data/manifest.yaml";
const CACHE_DIR_NAME: &str = "instant";
const MANIFEST_FILE: &str = "ludusavi-manifest.yaml";
const META_FILE: &str = "ludusavi-manifest.etag";
const LOCK_FILE: &str = "ludusavi-manifest.lock";

/// How long a cached manifest is trusted before the ETag is revalidated.
const MANIFEST_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// Get the cache directory path for ludusavi data
fn cache_dir() -> Result<PathBuf> {
    let mut path = dirs::cache_dir().context("Unable to resolve cache directory")?;
    path.push(CACHE_DIR_NAME);
    Ok(path)
}

/// Get the full path to the cached manifest file
pub fn manifest_cache_path() -> Result<PathBuf> {
    Ok(cache_dir()?.join(MANIFEST_FILE))
}

#[derive(Debug, Default)]
struct ManifestMeta {
    etag: Option<String>,
    checked_unix: Option<u64>,
    source: Option<SourceStamp>,
}

impl ManifestMeta {
    fn etag_for(&self, source: Option<SourceStamp>) -> Option<&str> {
        if source.is_some() && self.source == source {
            self.etag.as_deref()
        } else {
            None
        }
    }
}

/// Older metadata may contain only an ETag, or an ETag and check time.
/// A validator or check time is reusable only with a matching source stamp.
fn parse_meta(contents: &str) -> ManifestMeta {
    let mut lines = contents.lines();
    let etag = lines
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned);
    let checked_unix = lines.next().and_then(|line| line.trim().parse().ok());
    let source = lines.next().and_then(|line| {
        let (len, mtime_ns) = line.split_once(' ')?;
        Some(SourceStamp {
            len: len.parse().ok()?,
            mtime_ns: mtime_ns.parse().ok()?,
        })
    });

    ManifestMeta {
        etag,
        checked_unix,
        source,
    }
}

fn read_meta(cache_path: &Path) -> ManifestMeta {
    fs::read_to_string(cache_path.with_file_name(META_FILE))
        .map(|contents| parse_meta(&contents))
        .unwrap_or_default()
}

fn save_meta(cache_path: &Path, etag: Option<&str>, source: SourceStamp) -> Result<()> {
    let contents = format!(
        "{}\n{}\n{} {}\n",
        etag.unwrap_or_default(),
        now_unix(),
        source.len,
        source.mtime_ns,
    );
    write_atomic(&cache_path.with_file_name(META_FILE), contents.as_bytes())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

fn manifest_is_stale(source: Option<SourceStamp>, meta: &ManifestMeta) -> bool {
    let Some(source) = source else {
        return true;
    };
    if meta.source.is_some_and(|cached| cached != source) {
        return true;
    }

    let checked = meta
        .checked_unix
        .filter(|_| meta.source == Some(source))
        .unwrap_or((source.mtime_ns / 1_000_000_000) as u64);
    now_unix().saturating_sub(checked) >= MANIFEST_MAX_AGE.as_secs()
}

fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("Failed to build Ludusavi manifest HTTP client")
}

/// Download and validate a replacement, or revalidate the existing revision.
fn download_manifest(
    cache_path: &Path,
    source: Option<SourceStamp>,
    etag: Option<&str>,
) -> Result<Option<(SourceStamp, LudusaviManifest)>> {
    let mut request = http_client()?.get(MANIFEST_URL);
    if let Some(etag) = etag {
        request = request.header("If-None-Match", etag);
    }

    let mut response = request
        .send()
        .context("Failed to request Ludusavi manifest")?;

    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        let source = source
            .filter(|_| etag.is_some() && source_stamp(cache_path) == source)
            .context("Received HTTP 304 without a matching cached Ludusavi manifest")?;
        save_meta(cache_path, etag, source)?;
        return Ok(None);
    }

    let status = response.status();
    anyhow::ensure!(
        status.is_success(),
        "Failed to download Ludusavi manifest: HTTP {status}"
    );

    let new_etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);

    let parent = cache_path
        .parent()
        .context("Manifest cache path has no parent directory")?;
    fs::create_dir_all(parent)?;

    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .context("Failed to create Ludusavi manifest temp file")?;

    let progress = create_download_progress(response.content_length());
    let mut downloaded = 0u64;
    let mut buffer = [0u8; 16 * 1024];

    loop {
        let bytes_read = response
            .read(&mut buffer)
            .context("Failed to read Ludusavi manifest body")?;
        if bytes_read == 0 {
            break;
        }

        temp.write_all(&buffer[..bytes_read])
            .context("Failed to write Ludusavi manifest cache")?;

        downloaded += bytes_read as u64;
        progress.set_position(downloaded);
    }

    temp.flush().context("Failed to flush Ludusavi manifest")?;
    let downloaded = publish_manifest(temp, cache_path, new_etag.as_deref())?;
    progress.finish_with_message("Download complete");

    Ok(Some(downloaded))
}

fn publish_manifest(
    temp: tempfile::NamedTempFile,
    cache_path: &Path,
    etag: Option<&str>,
) -> Result<(SourceStamp, LudusaviManifest)> {
    let manifest = read_manifest(temp.path()).context("Invalid downloaded Ludusavi manifest")?;
    anyhow::ensure!(
        !manifest.is_empty(),
        "Downloaded Ludusavi manifest is empty"
    );
    let source =
        source_stamp(temp.path()).context("Failed to stat downloaded Ludusavi manifest")?;

    temp.persist(cache_path)
        .map_err(|err| err.error)
        .context("Failed to store Ludusavi manifest cache")?;

    // The YAML is usable even if writing the metadata fails.
    if let Err(error) = save_meta(cache_path, etag, source) {
        eprintln!("Failed to store Ludusavi manifest metadata: {error:#}");
    }
    Ok((source, manifest))
}

/// Write `contents` to `path` via a temporary file in the same directory so a
/// crash can never leave a truncated cache behind.
fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .context("Cache path has no parent directory")?;
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).context("Failed to create cache temp file")?;
    temp.write_all(contents)
        .context("Failed to write cache temp file")?;
    temp.flush().context("Failed to flush cache temp file")?;
    temp.persist(path)
        .map_err(|err| err.error)
        .context("Failed to replace cache file")?;
    Ok(())
}

fn create_download_progress(total_size: Option<u64>) -> ProgressBar {
    let pb = if let Some(size) = total_size {
        ProgressBar::new(size)
    } else {
        ProgressBar::new_spinner()
    };

    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({eta})")
            .unwrap()
            .progress_chars("#>-"),
    );

    pb.set_message("Downloading Ludusavi manifest");
    pb
}

fn refresh_manifest(cache_path: &Path) -> Result<Option<(SourceStamp, LudusaviManifest)>> {
    let parent = cache_path
        .parent()
        .context("Manifest cache path has no parent directory")?;
    fs::create_dir_all(parent)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(parent.join(LOCK_FILE))
        .context("Failed to open Ludusavi manifest refresh lock")?;
    lock.lock()
        .context("Failed to lock Ludusavi manifest cache")?;

    // Another process may have refreshed while this one waited for the lock.
    let meta = read_meta(cache_path);
    let source = source_stamp(cache_path);
    if !manifest_is_stale(source, &meta) {
        return Ok(None);
    }

    let etag = meta.etag_for(source);
    let result = download_manifest(cache_path, source, etag);
    if result.is_err()
        && let Some(source) = source.filter(|stamp| source_stamp(cache_path) == Some(*stamp))
        && let Err(error) = save_meta(cache_path, etag, source)
    {
        eprintln!("Failed to store Ludusavi manifest metadata: {error:#}");
    }
    result
}

pub(super) struct CachedManifest {
    pub path: PathBuf,
    pub downloaded: Option<(SourceStamp, LudusaviManifest)>,
}

/// Refresh the manifest when stale and return any data parsed during the refresh.
pub(super) fn ensure_cached() -> Result<CachedManifest> {
    let path = manifest_cache_path()?;
    if !manifest_is_stale(source_stamp(&path), &read_meta(&path)) {
        return Ok(CachedManifest {
            path,
            downloaded: None,
        });
    }

    let result = if tokio::runtime::Handle::try_current().is_ok() {
        // Reqwest's blocking client must run outside the Tokio runtime.
        std::thread::scope(|scope| scope.spawn(|| refresh_manifest(&path)).join())
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    } else {
        refresh_manifest(&path)
    };
    let downloaded = match result {
        Ok(downloaded) => downloaded,
        Err(error) if path.is_file() => {
            eprintln!("Using cached Ludusavi manifest after refresh failed: {error:#}");
            None
        }
        Err(error) => return Err(error),
    };
    Ok(CachedManifest { path, downloaded })
}

/// Read a manifest YAML file from disk.
pub fn read_manifest(cache_path: &Path) -> Result<LudusaviManifest> {
    let yaml = fs::read_to_string(cache_path)
        .with_context(|| format!("Failed to read cached manifest at {}", cache_path.display()))?;

    let manifest: LudusaviManifest =
        serde_yaml::from_str(&yaml).context("Failed to parse Ludusavi manifest YAML")?;

    Ok(manifest)
}

/// Get the last update status message
pub fn manifest_status() -> String {
    let cache_path = match manifest_cache_path() {
        Ok(p) => p,
        Err(_) => return "Cache directory unavailable".to_string(),
    };

    if cache_path.exists() {
        match fs::metadata(&cache_path) {
            Ok(meta) => {
                if let Ok(modified) = meta.modified()
                    && let Ok(elapsed) = modified.elapsed()
                {
                    let hours = elapsed.as_secs() / 3600;
                    if hours < 1 {
                        let mins = elapsed.as_secs() / 60;
                        return format!("Updated {} min ago", mins);
                    } else if hours < 24 {
                        return format!("Updated {}h ago", hours);
                    } else {
                        let days = hours / 24;
                        return format!("Updated {}d ago", days);
                    }
                }
                "Cached".to_string()
            }
            Err(_) => "Cached (stat failed)".to_string(),
        }
    } else {
        "Not cached".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_legacy_manifest_uses_file_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join(MANIFEST_FILE);
        fs::write(&cache_path, "dummy").unwrap();

        let meta = parse_meta("\"abc123\"\n");
        let source = source_stamp(&cache_path);
        assert!(!manifest_is_stale(source, &meta));
        assert_eq!(meta.etag_for(source), None);
    }

    #[test]
    fn freshness_and_etag_require_the_same_local_revision() {
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join(MANIFEST_FILE);
        fs::write(&cache_path, "original").unwrap();
        let original = source_stamp(&cache_path).unwrap();
        save_meta(&cache_path, Some("\"abc123\""), original).unwrap();

        let meta = read_meta(&cache_path);
        assert!(!manifest_is_stale(Some(original), &meta));
        assert_eq!(meta.etag_for(Some(original)), Some("\"abc123\""));
        let stale_meta = ManifestMeta {
            checked_unix: Some(0),
            ..meta
        };
        assert!(manifest_is_stale(Some(original), &stale_meta));

        fs::write(&cache_path, "replacement").unwrap();
        let replacement = source_stamp(&cache_path);
        assert!(manifest_is_stale(replacement, &stale_meta));
        assert_eq!(stale_meta.etag_for(replacement), None);

        fs::remove_file(&cache_path).unwrap();
        assert!(manifest_is_stale(None, &stale_meta));
        assert_eq!(stale_meta.etag_for(None), None);
    }

    #[test]
    fn invalid_downloads_preserve_the_cached_manifest_and_etag() {
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join(MANIFEST_FILE);
        let original = "Original: {files: {}}";
        fs::write(&cache_path, original).unwrap();
        let source = source_stamp(&cache_path).unwrap();
        save_meta(&cache_path, Some("\"original\""), source).unwrap();

        for invalid in ["Game: [", "{}"] {
            let mut temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            temp.write_all(invalid.as_bytes()).unwrap();
            assert!(publish_manifest(temp, &cache_path, Some("\"replacement\"")).is_err());
            assert_eq!(fs::read_to_string(&cache_path).unwrap(), original);
            assert_eq!(
                read_meta(&cache_path).etag_for(Some(source)),
                Some("\"original\"")
            );
        }
    }

    #[test]
    fn validated_download_returns_parsed_data_and_records_its_revision() {
        let dir = tempfile::tempdir().unwrap();
        let cache_path = dir.path().join(MANIFEST_FILE);
        let mut temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        let yaml = "New Game: {files: {}}";
        temp.write_all(yaml.as_bytes()).unwrap();

        let (source, parsed) = publish_manifest(temp, &cache_path, Some("\"new\"")).unwrap();
        assert!(parsed.contains_key("New Game"));
        assert_eq!(fs::read_to_string(&cache_path).unwrap(), yaml);
        assert_eq!(source_stamp(&cache_path), Some(source));
        assert_eq!(
            read_meta(&cache_path).etag_for(Some(source)),
            Some("\"new\"")
        );
    }
}
