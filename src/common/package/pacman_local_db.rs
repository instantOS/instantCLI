//! Read installed package metadata from the pacman local database.
//!
//! `pacman -Qi` computes required-by data for every installed package, which is
//! slow on large systems. The local database stores the forward dependency and
//! provides data needed to derive the same map without invoking pacman.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PACMAN_LOCAL_DB_PATH: &str = "/var/lib/pacman/local";
const REQUIRED_BY_CACHE_VERSION: u32 = 1;
const MAX_REQUIRED_BY_CACHE_BYTES: u64 = 16 * 1024 * 1024;

/// Return installed packages that directly require each package.
///
/// Returns `None` when the local database cannot be read or parsed, so callers
/// can fall back to pacman's own computation.
pub(super) fn required_by_map() -> Option<BTreeMap<String, Vec<String>>> {
    let db_path = pacman_local_db_path()?;
    let fingerprint = database_fingerprint(&db_path)?;
    let cache_path = required_by_cache_path(&db_path);

    if let Some(cache_path) = &cache_path
        && let Some(cached) = read_required_by_cache(cache_path, &fingerprint)
    {
        return Some(cached);
    }

    let packages = read_pacman_local_packages(&db_path).ok()??;
    let required_by = build_required_by_map(&packages);

    if let Some(cache_path) = &cache_path {
        let _ = write_required_by_cache(cache_path, &fingerprint, &required_by);
    }

    Some(required_by)
}

pub(crate) struct PacmanInstalledPackage {
    pub(crate) name: String,
    pub(crate) size_bytes: u64,
    pub(crate) installed_at: Option<u64>,
}

/// Read installed package metadata for the package picker in one pass.
pub(crate) fn pacman_installed_packages() -> Result<Vec<PacmanInstalledPackage>> {
    let path = pacman_local_db_path().context("Could not locate the pacman local database")?;
    read_local_descriptions(&path)?
        .map(|desc| parse_installed_package(&desc?))
        .collect()
}

fn parse_installed_package(desc: &str) -> Result<PacmanInstalledPackage> {
    let mut name = None;
    // Pacman omits %SIZE% for packages whose installed size is zero.
    let mut size_bytes = 0;
    let mut installed_at = None;
    for (field, value) in description_fields(desc) {
        match field {
            "NAME" => name = Some(value),
            "SIZE" => size_bytes = value.parse().context("Invalid pacman installed size")?,
            "INSTALLDATE" => installed_at = value.parse().ok(),
            _ => {}
        }
    }

    Ok(PacmanInstalledPackage {
        name: name.context("Missing pacman package name")?.to_owned(),
        size_bytes,
        installed_at,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DatabaseFingerprint {
    db_path: String,
    entries_digest: String,
}

#[derive(Serialize, Deserialize)]
struct RequiredByCache {
    version: u32,
    fingerprint: DatabaseFingerprint,
    required_by: BTreeMap<String, Vec<String>>,
}

fn database_fingerprint(db_path: &Path) -> Option<DatabaseFingerprint> {
    let mut entries = Vec::new();

    for entry in fs::read_dir(db_path).ok()? {
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_dir() {
            continue;
        }

        let desc_path = entry.path().join("desc");
        let metadata = desc_path.metadata().ok()?;
        let modified_ns = metadata
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos();
        entries.push((
            entry.file_name().to_string_lossy().into_owned(),
            modified_ns,
            metadata.len(),
        ));
    }

    entries.sort_unstable();

    let mut hasher = Sha256::new();
    hasher.update(REQUIRED_BY_CACHE_VERSION.to_le_bytes());
    for (name, modified_ns, size) in entries {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(modified_ns.to_le_bytes());
        hasher.update(size.to_le_bytes());
    }

    Some(DatabaseFingerprint {
        db_path: db_path.to_string_lossy().into_owned(),
        entries_digest: hex::encode(hasher.finalize()),
    })
}

fn required_by_cache_path(db_path: &Path) -> Option<PathBuf> {
    let cache_dir = dirs::cache_dir()?
        .join("instant")
        .join("pacman-required-by");
    fs::create_dir_all(&cache_dir).ok()?;

    let mut hasher = Sha256::new();
    hasher.update(db_path.to_string_lossy().as_bytes());
    Some(cache_dir.join(format!("{}.bin", hex::encode(hasher.finalize()))))
}

fn read_required_by_cache(
    cache_path: &Path,
    fingerprint: &DatabaseFingerprint,
) -> Option<BTreeMap<String, Vec<String>>> {
    let metadata = fs::metadata(cache_path).ok()?;
    if metadata.len() > MAX_REQUIRED_BY_CACHE_BYTES {
        return None;
    }

    let bytes = fs::read(cache_path).ok()?;
    // Bound the decoder so a corrupt cache can only fail, not allocate
    // unbounded memory.
    let config = bincode::config::standard().with_limit::<{ 16 * 1024 * 1024 }>();
    let (cache, consumed): (RequiredByCache, usize) =
        bincode::serde::decode_from_slice(&bytes, config).ok()?;

    if consumed != bytes.len()
        || cache.version != REQUIRED_BY_CACHE_VERSION
        || &cache.fingerprint != fingerprint
    {
        return None;
    }

    Some(cache.required_by)
}

fn write_required_by_cache(
    cache_path: &Path,
    fingerprint: &DatabaseFingerprint,
    required_by: &BTreeMap<String, Vec<String>>,
) -> Result<()> {
    let cache = RequiredByCache {
        version: REQUIRED_BY_CACHE_VERSION,
        fingerprint: fingerprint.clone(),
        required_by: required_by.clone(),
    };
    let bytes = bincode::serde::encode_to_vec(&cache, bincode::config::standard())
        .context("Failed to serialize required-by cache")?;
    let directory = cache_path
        .parent()
        .context("Required-by cache path has no parent directory")?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)
        .context("Failed to create required-by cache temporary file")?;
    temp.write_all(&bytes)
        .context("Failed to write required-by cache")?;
    temp.flush().context("Failed to flush required-by cache")?;
    temp.persist(cache_path)
        .context("Failed to persist required-by cache")?;
    Ok(())
}

fn pacman_local_db_path() -> Option<PathBuf> {
    let configured = Command::new("pacman-conf")
        .arg("DBPath")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
            (!path.is_empty()).then(|| Path::new(&path).join("local"))
        });

    let path = configured.unwrap_or_else(|| PathBuf::from(PACMAN_LOCAL_DB_PATH));
    path.is_dir().then_some(path)
}

fn read_pacman_local_packages(db_path: &Path) -> Result<Option<Vec<LocalPackage>>> {
    let mut packages = Vec::new();

    for desc in read_local_descriptions(db_path)? {
        let Some(package) = parse_local_package(&desc?) else {
            // A malformed database entry means we cannot trust the derived map.
            return Ok(None);
        };
        packages.push(package);
    }

    Ok((!packages.is_empty()).then_some(packages))
}

fn read_local_descriptions(db_path: &Path) -> Result<impl Iterator<Item = Result<String>>> {
    let entries = fs::read_dir(db_path).with_context(|| {
        format!(
            "Failed to read pacman local database at {}",
            db_path.display()
        )
    })?;
    Ok(entries.filter_map(|entry| {
        match entry.and_then(|entry| Ok((entry.file_type()?, entry.path()))) {
            Ok((kind, path)) if kind.is_dir() => {
                let desc = path.join("desc");
                Some(
                    fs::read_to_string(&desc)
                        .with_context(|| format!("Failed to read {}", desc.display())),
                )
            }
            Ok(_) => None,
            Err(error) => Some(Err(error).context("Failed to read pacman local database entry")),
        }
    }))
}

#[derive(Debug)]
struct LocalPackage {
    name: String,
    version: String,
    depends: Vec<Dependency>,
    provides: Vec<Provide>,
}

#[derive(Debug, PartialEq, Eq)]
struct Dependency {
    name: String,
    version: Option<(VersionOperator, String)>,
}

#[derive(Debug, PartialEq, Eq)]
struct Provide {
    name: String,
    version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VersionOperator {
    Equal,
    GreaterOrEqual,
    LessOrEqual,
    Greater,
    Less,
}

fn parse_local_package(desc: &str) -> Option<LocalPackage> {
    let mut name = None;
    let mut version = None;
    let mut depends = Vec::new();
    let mut provides = Vec::new();
    for (field, line) in description_fields(desc) {
        match field {
            "NAME" => name = Some(line.to_string()),
            "VERSION" => version = Some(line.to_string()),
            "DEPENDS" => {
                if let Some(dependency) = parse_dependency(line) {
                    depends.push(dependency);
                }
            }
            "PROVIDES" => {
                if let Some(provide) = parse_provide(line) {
                    provides.push(provide);
                }
            }
            _ => {}
        }
    }

    Some(LocalPackage {
        name: name?,
        version: version?,
        depends,
        provides,
    })
}

fn description_fields(desc: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut field = None;
    desc.lines().map(str::trim).filter_map(move |line| {
        if let Some(name) = line
            .strip_prefix('%')
            .and_then(|line| line.strip_suffix('%'))
        {
            field = Some(name);
            return None;
        }
        field
            .filter(|_| !line.is_empty())
            .map(|field| (field, line))
    })
}

fn parse_dependency(spec: &str) -> Option<Dependency> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }

    let Some(operator_index) = spec.find(['<', '>', '=']) else {
        return Some(Dependency {
            name: spec.to_string(),
            version: None,
        });
    };

    let name = spec[..operator_index].trim();
    if name.is_empty() {
        return None;
    }

    let (operator, version) = parse_version_operator(&spec[operator_index..])?;
    let version = version.trim();
    Some(Dependency {
        name: name.to_string(),
        version: (!version.is_empty()).then(|| (operator, version.to_string())),
    })
}

fn parse_provide(spec: &str) -> Option<Provide> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }

    let Some((name, version)) = spec.split_once('=') else {
        return Some(Provide {
            name: spec.to_string(),
            version: None,
        });
    };

    let name = name.trim();
    if name.is_empty() {
        return None;
    }

    let version = version.trim();
    Some(Provide {
        name: name.to_string(),
        version: (!version.is_empty()).then(|| version.to_string()),
    })
}

fn parse_version_operator(spec: &str) -> Option<(VersionOperator, &str)> {
    if let Some(rest) = spec.strip_prefix(">=") {
        Some((VersionOperator::GreaterOrEqual, rest))
    } else if let Some(rest) = spec.strip_prefix("<=") {
        Some((VersionOperator::LessOrEqual, rest))
    } else if let Some(rest) = spec.strip_prefix('>') {
        Some((VersionOperator::Greater, rest))
    } else if let Some(rest) = spec.strip_prefix('<') {
        Some((VersionOperator::Less, rest))
    } else {
        spec.strip_prefix('=')
            .map(|rest| (VersionOperator::Equal, rest))
    }
}

fn build_required_by_map(packages: &[LocalPackage]) -> BTreeMap<String, Vec<String>> {
    let mut providers: HashMap<&str, Vec<(&str, Option<&str>)>> = HashMap::new();

    for package in packages {
        providers
            .entry(package.name.as_str())
            .or_default()
            .push((package.name.as_str(), Some(package.version.as_str())));
        for provide in &package.provides {
            providers
                .entry(provide.name.as_str())
                .or_default()
                .push((package.name.as_str(), provide.version.as_deref()));
        }
    }

    let mut required_by: BTreeMap<&str, BTreeSet<&str>> = packages
        .iter()
        .map(|package| (package.name.as_str(), BTreeSet::new()))
        .collect();

    for package in packages {
        for dependency in &package.depends {
            let Some(candidates) = providers.get(dependency.name.as_str()) else {
                continue;
            };

            for (provider, provider_version) in candidates {
                let satisfied = match &dependency.version {
                    None => true,
                    Some((operator, required_version)) => provider_version.is_some_and(|version| {
                        version_satisfies(version, *operator, required_version)
                    }),
                };
                if satisfied {
                    required_by
                        .get_mut(provider)
                        .expect("provider is always a known package")
                        .insert(package.name.as_str());
                }
            }
        }
    }

    required_by
        .into_iter()
        .map(|(name, dependents)| {
            (
                name.to_string(),
                dependents.into_iter().map(ToString::to_string).collect(),
            )
        })
        .collect()
}

fn version_satisfies(provided: &str, operator: VersionOperator, required: &str) -> bool {
    let ordering = pacman_version_cmp(provided, required);
    match operator {
        VersionOperator::Equal => ordering == Ordering::Equal,
        VersionOperator::GreaterOrEqual => ordering != Ordering::Less,
        VersionOperator::LessOrEqual => ordering != Ordering::Greater,
        VersionOperator::Greater => ordering == Ordering::Greater,
        VersionOperator::Less => ordering == Ordering::Less,
    }
}

/// Compare versions using pacman's `[epoch:]version[-release]` rules.
fn pacman_version_cmp(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }

    let (epoch_a, version_a, release_a) = parse_pacman_evr(a);
    let (epoch_b, version_b, release_b) = parse_pacman_evr(b);

    let mut ordering = rpmvercmp(epoch_a, epoch_b);
    if ordering == Ordering::Equal {
        ordering = rpmvercmp(version_a, version_b);
    }
    if ordering == Ordering::Equal
        && let (Some(release_a), Some(release_b)) = (release_a, release_b)
    {
        ordering = rpmvercmp(release_a, release_b);
    }
    ordering
}

fn parse_pacman_evr(evr: &str) -> (&str, &str, Option<&str>) {
    let bytes = evr.as_bytes();
    let mut digits_end = 0;
    while digits_end < bytes.len() && bytes[digits_end].is_ascii_digit() {
        digits_end += 1;
    }

    let (epoch, version_start) = if bytes.get(digits_end) == Some(&b':') {
        let epoch = if digits_end == 0 {
            "0"
        } else {
            &evr[..digits_end]
        };
        (epoch, digits_end + 1)
    } else {
        ("0", 0)
    };

    let release_separator = evr[digits_end..]
        .rfind('-')
        .map(|offset| digits_end + offset);
    let version_end = release_separator.unwrap_or(evr.len());
    let version = &evr[version_start..version_end];
    let release = release_separator.map(|index| &evr[index + 1..]);

    (epoch, version, release)
}

/// Port of libalpm's `rpmvercmp` segment comparison.
fn rpmvercmp(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }

    let a = a.as_bytes();
    let b = b.as_bytes();
    let mut one = 0;
    let mut two = 0;
    let mut body_start_one = 0;
    let mut body_start_two = 0;

    while one < a.len() && two < b.len() {
        while one < a.len() && !a[one].is_ascii_alphanumeric() {
            one += 1;
        }
        while two < b.len() && !b[two].is_ascii_alphanumeric() {
            two += 1;
        }

        if one >= a.len() || two >= b.len() {
            break;
        }

        if one - body_start_one != two - body_start_two {
            return if one - body_start_one < two - body_start_two {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }

        body_start_one = one;
        body_start_two = two;
        let numeric = a[body_start_one].is_ascii_digit();

        if numeric {
            while one < a.len() && a[one].is_ascii_digit() {
                one += 1;
            }
            while two < b.len() && b[two].is_ascii_digit() {
                two += 1;
            }
        } else {
            while one < a.len() && a[one].is_ascii_alphabetic() {
                one += 1;
            }
            while two < b.len() && b[two].is_ascii_alphabetic() {
                two += 1;
            }
        }

        if one == body_start_one {
            return Ordering::Less;
        }
        if two == body_start_two {
            return if numeric {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }

        let (mut segment_one, mut segment_two) = (body_start_one, body_start_two);
        if numeric {
            while segment_one < one && a[segment_one] == b'0' {
                segment_one += 1;
            }
            while segment_two < two && b[segment_two] == b'0' {
                segment_two += 1;
            }

            let length_one = one - segment_one;
            let length_two = two - segment_two;
            if length_one != length_two {
                return if length_one > length_two {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
            }
        }

        let segment_ordering = a[segment_one..one].cmp(&b[segment_two..two]);
        if segment_ordering != Ordering::Equal {
            return segment_ordering;
        }

        body_start_one = one;
        body_start_two = two;
    }

    if one >= a.len() && two >= b.len() {
        return Ordering::Equal;
    }

    let one_is_alpha = one < a.len() && a[one].is_ascii_alphabetic();
    let two_is_alpha = two < b.len() && b[two].is_ascii_alphabetic();
    if (one >= a.len() && !two_is_alpha) || one_is_alpha {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_pacman_versions_like_vercmp() {
        assert_eq!(pacman_version_cmp("1.0", "1.0-1"), Ordering::Equal);
        assert_eq!(pacman_version_cmp("1.0-1", "1.0-2"), Ordering::Less);
        assert_eq!(pacman_version_cmp("1:1.0", "2.0"), Ordering::Greater);
        assert_eq!(pacman_version_cmp("1.0beta", "1.0"), Ordering::Less);
        assert_eq!(pacman_version_cmp("1.01", "1.1"), Ordering::Equal);
        assert_eq!(pacman_version_cmp("1.0~rc1", "1.0"), Ordering::Greater);
        assert_eq!(pacman_version_cmp("2.0", "2.0-13"), Ordering::Equal);
        assert_eq!(pacman_version_cmp("4.34", "1:001"), Ordering::Less);
        assert_eq!(pacman_version_cmp("1.0-1", "1.0-1.1"), Ordering::Less);
    }

    #[test]
    fn parses_local_pacman_desc_dependencies_and_provides() {
        let package = parse_local_package(
            "\
%NAME%
libfoo

%VERSION%
1.2.3-4

%DEPENDS%
bar
baz>=2.0

%PROVIDES%
libfoo.so=1
",
        )
        .expect("valid local package description");

        assert_eq!(package.name, "libfoo");
        assert_eq!(package.version, "1.2.3-4");
        assert_eq!(package.depends.len(), 2);
        assert_eq!(package.depends[0].name, "bar");
        assert_eq!(package.depends[0].version, None);
        assert_eq!(package.depends[1].name, "baz");
        assert_eq!(
            package.depends[1].version,
            Some((VersionOperator::GreaterOrEqual, "2.0".to_string()))
        );
        assert_eq!(package.provides.len(), 1);
        assert_eq!(package.provides[0].name, "libfoo.so");
        assert_eq!(package.provides[0].version.as_deref(), Some("1"));
    }

    #[test]
    fn builds_reverse_dependencies_from_local_package_data() {
        let packages = vec![
            local_package("libfoo", "1.0-1", &[], &["libfoo.so=1"]),
            local_package("libbar", "1.0-1", &[], &["libbar.so"]),
            local_package("app", "1.0-1", &["libfoo.so>=1"], &[]),
            local_package("old-app", "1.0-1", &["libfoo.so=2"], &[]),
            local_package("unversioned-app", "1.0-1", &["libfoo.so"], &[]),
            local_package("self-name-app", "1.0-1", &["libfoo"], &[]),
            local_package("needs-versioned-provide", "1.0-1", &["libbar.so>=1"], &[]),
            local_package("bash", "5.2-1", &[], &["sh"]),
            local_package("shell-user", "1.0-1", &["sh"], &[]),
        ];

        let required_by = build_required_by_map(&packages);

        assert_eq!(
            required_by["libfoo"],
            vec![
                "app".to_string(),
                "self-name-app".to_string(),
                "unversioned-app".to_string()
            ]
        );
        assert_eq!(required_by["bash"], vec!["shell-user".to_string()]);
        assert!(required_by["libbar"].is_empty());
        assert!(required_by["old-app"].is_empty());
        assert!(required_by["needs-versioned-provide"].is_empty());
        assert!(!required_by.contains_key("libfoo.so"));
    }

    #[test]
    fn database_fingerprint_changes_with_package_db_entries() {
        let directory = tempfile::tempdir().unwrap();
        let package_dir = directory.path().join("example-1.0-1");
        fs::create_dir(&package_dir).unwrap();
        let desc_path = package_dir.join("desc");
        fs::write(&desc_path, "%NAME%\nexample\n").unwrap();

        let first = database_fingerprint(directory.path()).expect("fingerprint");

        fs::write(&desc_path, "%NAME%\nexample\n\n%DEPENDS%\nlibfoo\n").unwrap();
        let second = database_fingerprint(directory.path()).expect("fingerprint");
        assert_ne!(first, second);

        let other_dir = directory.path().join("other-1.0-1");
        fs::create_dir(&other_dir).unwrap();
        fs::write(other_dir.join("desc"), "%NAME%\nother\n").unwrap();
        let third = database_fingerprint(directory.path()).expect("fingerprint");
        assert_ne!(second, third);
    }

    #[test]
    fn required_by_cache_requires_matching_fingerprint() {
        let directory = tempfile::tempdir().unwrap();
        let cache_path = directory.path().join("required-by.json");
        let fingerprint = DatabaseFingerprint {
            db_path: "/var/lib/pacman/local".to_string(),
            entries_digest: "abc".to_string(),
        };
        let required_by = BTreeMap::from([(
            "libfoo".to_string(),
            vec!["app".to_string(), "other-app".to_string()],
        )]);

        write_required_by_cache(&cache_path, &fingerprint, &required_by).unwrap();

        assert_eq!(
            read_required_by_cache(&cache_path, &fingerprint),
            Some(required_by)
        );

        let stale = DatabaseFingerprint {
            entries_digest: "def".to_string(),
            ..fingerprint
        };
        assert_eq!(read_required_by_cache(&cache_path, &stale), None);
    }

    fn local_package(
        name: &str,
        version: &str,
        depends: &[&str],
        provides: &[&str],
    ) -> LocalPackage {
        LocalPackage {
            name: name.to_string(),
            version: version.to_string(),
            depends: depends
                .iter()
                .filter_map(|dependency| parse_dependency(dependency))
                .collect(),
            provides: provides
                .iter()
                .filter_map(|provide| parse_provide(provide))
                .collect(),
        }
    }
}
