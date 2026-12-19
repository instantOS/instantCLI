use crate::common::home_dir;
use crate::dot::config::{self, DotfileConfig};
use crate::dot::db::Database;
use crate::dot::dotfile::{Dotfile, SourceKind};
use crate::dot::dotfilerepo::{DotfileDir, DotfileRepo};
use crate::dot::menu::repo_actions::build_repo_preview;
use crate::dot::types::{DotsDirSelectItem, RepoMenuItem};
use crate::dot::utils::{filter_dotfiles_by_path, get_all_dotfiles, resolve_dotfile_path};
use crate::menu_utils::{ConfirmResult, FzfWrapper, HeaderBuilder};
use crate::ui::prelude::*;
use anyhow::Result;
use colored::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Statistics for directory add operation
pub struct DirectoryAddStats {
    pub updated_count: usize,
    pub unchanged_count: usize,
    pub added_count: usize,
    pub modified_repos: HashSet<PathBuf>,
}

impl DirectoryAddStats {
    pub fn new() -> Self {
        Self {
            updated_count: 0,
            unchanged_count: 0,
            added_count: 0,
            modified_repos: HashSet::new(),
        }
    }

    pub fn has_changes(&self) -> bool {
        self.updated_count > 0 || self.unchanged_count > 0 || self.added_count > 0
    }
}

fn format_target_display(target_path: &Path) -> String {
    let home = crate::dot::sources::home_dir();
    target_path
        .strip_prefix(&home)
        .map(|p| format!("~/{}", p.display()))
        .unwrap_or_else(|_| target_path.display().to_string())
}

/// Prompt the user to select one of the configured repositories
fn select_repo(config: &DotfileConfig, db: &Database, target_path: &Path) -> Result<config::Repo> {
    if config.repos.is_empty() {
        return Err(anyhow::anyhow!("No repositories configured"));
    }

    let items: Vec<RepoMenuItem> = config
        .repos
        .iter()
        .filter(|r| {
            if r.read_only {
                println!(
                    "{} Skipping read-only repository '{}'",
                    char::from(NerdFont::ArrowRight).to_string().blue(),
                    r.name
                );
                false
            } else {
                let repo_root = config.repos_path().join(&r.name);
                match crate::dot::insignore::match_repo_target_path(&repo_root, target_path) {
                    Ok(Some(ignore_file)) => {
                        println!(
                            "{}",
                            crate::dot::insignore::format_repo_skip_message(
                                &r.name,
                                target_path,
                                &ignore_file
                            )
                        );
                        false
                    }
                    Ok(None) => true,
                    Err(err) => {
                        eprintln!(
                            "{} Failed to evaluate .insignore for repository '{}': {}",
                            char::from(NerdFont::Warning).to_string().yellow(),
                            r.name,
                            err
                        );
                        false
                    }
                }
            }
        })
        .map(|repo| RepoMenuItem {
            preview: build_repo_preview(&repo.name, config, db),
            repo: repo.clone(),
        })
        .collect();

    if items.is_empty() {
        return Err(anyhow::anyhow!(
            "No writable repositories available for this path"
        ));
    }

    let display = format_target_display(target_path);
    let header = HeaderBuilder::new(NerdFont::Folder, "Select Repository")
        .subtitle(display)
        .build();

    match FzfWrapper::builder()
        .header(header)
        .prompt("Select")
        .responsive_layout()
        .items(items)
        .select_one()
        .map_err(|e| anyhow::anyhow!("Selection error: {}", e))?
    {
        crate::menu_utils::DialogOutcome::Submitted(item) => Ok(item.repo),
        crate::menu_utils::DialogOutcome::Cancelled => {
            Err(anyhow::anyhow!("No repository selected"))
        }
    }
}

/// Prompt the user to select one of the repo's configured `dots_dirs`
fn select_dots_dir(
    config: &DotfileConfig,
    dotfile_repo: &DotfileRepo,
    target_path: &Path,
    config_path: Option<&str>,
) -> Result<Option<DotfileDir>> {
    let home = crate::dot::sources::home_dir();
    let is_root_target = !target_path.starts_with(&home);
    let dirs: Vec<_> = dotfile_repo
        .dotfile_dirs
        .iter()
        .filter(|d| d.is_root() == is_root_target)
        .cloned()
        .collect();

    if dirs.is_empty() {
        if is_root_target {
            if dotfile_repo.is_external(config) {
                anyhow::bail!(
                    "Repository '{}' is external and cannot create a root dotfile directory.\n\
                     Choose a writable InstantCLI repository with an editable instantdots.toml.",
                    dotfile_repo.name
                );
            }
            println!(
                "{} Repository '{}' has no directory for root-owned dotfiles.",
                char::from(NerdFont::Info),
                dotfile_repo.name
            );
            println!("  Dotfile directories ending in '_root' store root-owned dotfiles.");
            if FzfWrapper::confirm("Create 'dots_root' and add this file there?")?
                == ConfirmResult::Yes
            {
                super::alternative::create_and_activate_subdir(
                    config,
                    &dotfile_repo.name,
                    "dots_root",
                    config_path,
                )?;
                let is_active = true;
                return Ok(Some(DotfileDir::new_no_create(
                    "dots_root",
                    &dotfile_repo.local_path(config)?,
                    is_active,
                )?));
            }
            return Ok(None);
        }
        return Err(anyhow::anyhow!(
            "Repository '{}' has no configured dots_dirs for {} paths",
            dotfile_repo.name,
            if is_root_target { "root" } else { "home" }
        ));
    }

    if dirs.len() == 1 {
        return Ok(Some(dirs[0].clone()));
    }

    let items: Vec<DotsDirSelectItem> = dirs
        .into_iter()
        .map(|dots_dir| DotsDirSelectItem {
            dots_dir,
            repo_name: dotfile_repo.name.clone(),
        })
        .collect();

    let display = format_target_display(target_path);
    let header = HeaderBuilder::new(
        NerdFont::Folder,
        format!("Select Directory in '{}'", dotfile_repo.name),
    )
    .subtitle(display)
    .build();

    match FzfWrapper::builder()
        .header(header)
        .prompt("Select")
        .responsive_layout()
        .items(items)
        .select_one()
        .map_err(|e| anyhow::anyhow!("Selection error: {}", e))?
    {
        crate::menu_utils::DialogOutcome::Submitted(item) => Ok(Some(item.dots_dir)),
        crate::menu_utils::DialogOutcome::Cancelled => {
            Err(anyhow::anyhow!("No dots directory selected"))
        }
    }
}

pub enum AddDestination<'a> {
    Prompt,
    Choose,
    Repository {
        name: &'a str,
        subdir: Option<&'a str>,
    },
}

#[derive(Clone, Copy)]
pub struct AddPolicy {
    pub force: bool,
    pub kind: SourceKind,
}

impl AddPolicy {
    pub const PLAIN: Self = Self {
        force: false,
        kind: SourceKind::Plain,
    };
}

pub struct AddOptions<'a> {
    pub add_all: bool,
    pub destination: AddDestination<'a>,
    pub policy: AddPolicy,
    /// Allow adding/updating root-owned dotfiles
    pub include_root: bool,
}

/// Add dotfiles to tracking or update existing tracked files
///
/// Behavior:
/// - For tracked files: Update the source file (fetch behavior)
/// - For untracked files: Prompt to add them to a repository
/// - For directories without --all: Only update tracked files
/// - For directories with --all: Update tracked files AND add untracked files
/// - With --choose: Pick which repo/subdir to add the file to
pub fn add_dotfile(
    config: &DotfileConfig,
    db: &Database,
    path: &str,
    options: &AddOptions,
    config_path: Option<&str>,
    debug: bool,
) -> Result<()> {
    let all_dotfiles = get_all_dotfiles(config, db, options.include_root)?;
    let target_path = resolve_dotfile_path(path, options.include_root, true)?;
    let home = home_dir();

    // Get tracked dotfiles within the specified path
    let tracked_dotfiles = filter_dotfiles_by_path(&all_dotfiles, &target_path);

    if options.policy.kind == SourceKind::Age
        && let Some(file) = tracked_dotfiles
            .iter()
            .find(|file| file.kind == SourceKind::Plain)
    {
        anyhow::bail!(
            "{} is already tracked as plaintext. Convert it with 'ins dot encrypt' before using --encrypt.",
            file.target_path.display()
        );
    }

    if matches!(options.destination, AddDestination::Choose) {
        anyhow::ensure!(target_path.is_file(), "--choose requires a single file");
        if tracked_dotfiles.is_empty()
            && !options.policy.force
            && let Some(ignore_file) = crate::dot::insignore::match_home_path(&target_path)?
        {
            println!(
                "{}",
                crate::dot::insignore::format_skip_message(&target_path, &ignore_file)
            );
            return Ok(());
        }

        return super::alternative::pick_destination_and_add(
            config,
            &target_path,
            options.policy,
            config_path,
        );
    }

    let mut stats = DirectoryAddStats::new();

    // Update tracked files
    if !tracked_dotfiles.is_empty() {
        update_tracked_dotfiles(&tracked_dotfiles, config, db, &mut stats, debug)?;
    }

    // Handle untracked files
    if options.add_all {
        // Scan for untracked files and add them
        let (_, untracked_files) =
            scan_and_categorize_files(&target_path, &all_dotfiles, options.policy.force)?;
        add_untracked_files(
            &untracked_files,
            config,
            db,
            &mut stats,
            options,
            config_path,
        )?;
    } else if target_path.is_file() && tracked_dotfiles.is_empty() {
        if !options.policy.force
            && let Some(ignore_file) = crate::dot::insignore::match_home_path(&target_path)?
        {
            println!(
                "{}",
                crate::dot::insignore::format_skip_message(&target_path, &ignore_file)
            );
            return Ok(());
        }

        // Single untracked file - prompt to add it
        if let Some(repo_path) = add_new_file(config, db, &target_path, options, config_path)? {
            stats.added_count += 1;
            stats.modified_repos.insert(repo_path);
        }
    } else if tracked_dotfiles.is_empty() {
        // Directory with no tracked files
        let relative_dir = target_path.strip_prefix(&home).unwrap_or(&target_path);
        emit(
            Level::Info,
            "dot.add.no_tracked",
            &format!(
                "{} No tracked files found in ~/{}\n  Use 'ins dot add --all ~/{} to add untracked files",
                char::from(NerdFont::Info),
                relative_dir.display(),
                relative_dir.display()
            ),
            None,
        );
        return Ok(());
    }

    db.cleanup_hashes(config.hash_cleanup_days)?;
    print_directory_add_summary(&stats);

    Ok(())
}

/// Add a new untracked file and return the repo path
fn add_new_file(
    config: &DotfileConfig,
    db: &Database,
    full_path: &Path,
    options: &AddOptions,
    config_path: Option<&str>,
) -> Result<Option<PathBuf>> {
    use super::alternative::add_to_destination;
    use crate::dot::dotfilerepo::DotfileRepo;
    use crate::dot::override_config::DotfileSource;

    let home = home_dir();

    let (repo_config, dotfile_repo, chosen_dir) = if let AddDestination::Repository {
        name: repo_name,
        subdir,
    } = options.destination
    {
        let repo_config = config
            .repos
            .iter()
            .find(|repo| repo.name == repo_name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Repository '{}' not found", repo_name))?;

        if !repo_config.enabled {
            anyhow::bail!("Repository '{}' is disabled", repo_name);
        }
        if repo_config.read_only {
            anyhow::bail!("Repository '{}' is read-only", repo_name);
        }
        if !options.policy.force && is_path_ignored_by_repo(config, &repo_config.name, full_path)? {
            return Ok(None);
        }

        let dotfile_repo = DotfileRepo::new(config, repo_config.name.clone())?;
        let chosen_dir = match subdir {
            Some(subdir) => {
                let is_root_target = !full_path.starts_with(&home);
                dotfile_repo
                    .dotfile_dirs
                    .iter()
                    .find(|dir| {
                        dir.path.file_name().and_then(|name| name.to_str()) == Some(subdir)
                            && dir.is_root() == is_root_target
                    })
                    .cloned()
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Repository '{}' has no {} subdirectory '{}'",
                            repo_name,
                            if is_root_target { "root" } else { "home" },
                            subdir
                        )
                    })?
            }
            None => select_dots_dir(config, &dotfile_repo, full_path, config_path)?
                .ok_or_else(|| anyhow::anyhow!("No dots directory selected"))?,
        };
        (repo_config, dotfile_repo, chosen_dir)
    } else {
        loop {
            let repo_config = select_repo(config, db, full_path)?;
            let dotfile_repo = DotfileRepo::new(config, repo_config.name.clone())?;

            if !options.policy.force
                && is_path_ignored_by_repo(config, &repo_config.name, full_path)?
            {
                return Ok(None);
            }

            if let Some(chosen_dir) =
                select_dots_dir(config, &dotfile_repo, full_path, config_path)?
            {
                break (repo_config, dotfile_repo, chosen_dir);
            }
        }
    };

    // Build destination info
    let repo_base = dotfile_repo.local_path(config)?;
    let dest = DotfileSource {
        repo_name: repo_config.name.clone(),
        subdir_name: chosen_dir
            .path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| ".".to_string()),
        source_path: chosen_dir.path.clone(),
    };

    if add_to_destination(config, db, full_path, &dest, options.policy)? {
        Ok(Some(repo_base))
    } else {
        Ok(None)
    }
}

fn is_path_ignored_by_repo(
    config: &DotfileConfig,
    repo_name: &str,
    target_path: &Path,
) -> Result<bool> {
    let repo_root = config.repos_path().join(repo_name);

    if let Some(ignore_file) =
        crate::dot::insignore::match_repo_target_path(&repo_root, target_path)?
    {
        println!(
            "{}",
            crate::dot::insignore::format_skip_message(target_path, &ignore_file)
        );
        return Ok(true);
    }

    Ok(false)
}

/// Scan directory and categorize files as tracked or untracked
fn scan_and_categorize_files(
    dir_path: &Path,
    all_dotfiles: &HashMap<PathBuf, Dotfile>,
    force: bool,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut tracked_files = Vec::new();
    let mut untracked_files = Vec::new();

    for entry in WalkDir::new(dir_path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|entry| {
            let path_str = entry.path().to_string_lossy();
            !path_str.contains("/.git/")
        })
    {
        if entry.file_type().is_file() {
            let file_path = entry.path();

            if all_dotfiles.contains_key(file_path) {
                tracked_files.push(file_path.to_path_buf());
            } else if !force
                && let Some(ignore_file) = crate::dot::insignore::match_home_path(file_path)?
            {
                println!(
                    "{}",
                    crate::dot::insignore::format_skip_message(file_path, &ignore_file)
                );
            } else {
                untracked_files.push(file_path.to_path_buf());
            }
        }
    }

    Ok((tracked_files, untracked_files))
}

/// Update a single tracked dotfile and return whether it was updated or unchanged
fn update_single_dotfile(dotfile: &Dotfile, config: &DotfileConfig, db: &Database) -> Result<bool> {
    let old_source_hash = if dotfile.source_path.exists() {
        Some(Dotfile::compute_hash(&dotfile.source_path)?)
    } else {
        None
    };

    dotfile.fetch(db, config)?;

    let new_source_hash = Dotfile::compute_hash(&dotfile.source_path)?;
    let has_changes = old_source_hash.as_ref() != Some(&new_source_hash);

    let home = home_dir();
    let relative_path = dotfile
        .target_path
        .strip_prefix(&home)
        .unwrap_or(&dotfile.target_path);

    if has_changes {
        println!(
            "{} Updated ~/{} (changes detected)",
            char::from(NerdFont::Check),
            relative_path.display().to_string().green()
        );
    } else {
        let repo_name = crate::dot::git::get_repo_name_for_dotfile(dotfile, config);
        let subdir_name = crate::dot::git::get_dotfile_dir_name(dotfile, config);
        println!(
            "{} ~/{} is already up to date in {}/{}",
            char::from(NerdFont::Check).to_string().dimmed(),
            relative_path.display().to_string().dimmed(),
            repo_name.as_str().dimmed(),
            subdir_name.dimmed()
        );
    }

    Ok(has_changes)
}

/// Update multiple tracked dotfiles
fn update_tracked_dotfiles(
    dotfiles: &[&Dotfile],
    config: &DotfileConfig,
    db: &Database,
    stats: &mut DirectoryAddStats,
    debug: bool,
) -> Result<()> {
    for dotfile in dotfiles {
        // Check if repo is read-only
        let repo_name = crate::dot::git::get_repo_name_for_dotfile(dotfile, config);
        if let Some(repo) = config.repos.iter().find(|r| r.name == repo_name.as_str())
            && repo.read_only
        {
            println!(
                "{} Skipping update for read-only repository '{}'",
                char::from(NerdFont::ArrowRight).to_string().blue(),
                repo.name
            );
            continue;
        }

        let was_updated = update_single_dotfile(dotfile, config, db)?;
        if was_updated {
            stats.updated_count += 1;
            let dotfile_repo = DotfileRepo::new(config, repo_name.to_string())?;
            let repo_path = dotfile_repo.local_path(config)?;

            // Automatically stage the updated file
            // resolve_dotfile_path might be needed if source_path is not absolute, but Dotfile struct seems to keep absolute paths.
            // checking dotfile.rs... source_path should be absolute.
            if let Err(e) =
                crate::dot::git::repo_ops::git_add(&repo_path, &dotfile.source_path, debug)
            {
                eprintln!(
                    "{} Failed to stage file: {}",
                    char::from(NerdFont::Warning).to_string().yellow(),
                    e
                );
            }

            stats.modified_repos.insert(repo_path);
        } else {
            stats.unchanged_count += 1;
        }
    }
    Ok(())
}

/// Add multiple untracked files
fn add_untracked_files(
    file_paths: &[PathBuf],
    config: &DotfileConfig,
    db: &Database,
    stats: &mut DirectoryAddStats,
    options: &AddOptions,
    config_path: Option<&str>,
) -> Result<()> {
    if file_paths.is_empty() {
        return Ok(());
    }

    println!(
        "\n{} Adding {} untracked file(s)...",
        char::from(NerdFont::Info),
        file_paths.len()
    );

    for file_path in file_paths {
        if let Some(repo_path) = add_new_file(config, db, file_path, options, config_path)? {
            stats.added_count += 1;
            stats.modified_repos.insert(repo_path);
        }
    }

    Ok(())
}

/// Print summary of directory add operation
fn print_directory_add_summary(stats: &DirectoryAddStats) {
    if stats.has_changes() {
        emit(
            Level::Success,
            "dot.add.complete",
            &format!(
                "{} Complete: {} updated, {} unchanged{}",
                char::from(NerdFont::Check),
                stats.updated_count,
                stats.unchanged_count,
                if stats.added_count > 0 {
                    format!(", {} added", stats.added_count)
                } else {
                    String::new()
                }
            ),
            None,
        );

        if !stats.modified_repos.is_empty() {
            let mut repos: Vec<_> = stats.modified_repos.iter().collect();
            repos.sort();

            println!(
                "{} Modified repositories:",
                char::from(NerdFont::Info).to_string().blue()
            );
            for repo_path in repos {
                println!("  {}", repo_path.display().to_string().cyan());
            }
        }
    } else {
        emit(
            Level::Info,
            "dot.add.no_changes",
            &format!("{} No changes to process", char::from(NerdFont::Info)),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::dot::{encryption, test_util::setup_encrypt_test_env};
    use crate::menu_utils::MockQueue;

    const ENCRYPT: AddPolicy = AddPolicy {
        force: true,
        kind: SourceKind::Age,
    };

    #[test]
    #[serial_test::serial]
    fn encrypted_add_requires_recipients_and_preserves_encryption_through_picker() -> Result<()> {
        let env = setup_encrypt_test_env();
        let target = env.home.join("secret");
        fs::write(&target, "private data")?;
        let encrypted = env.dots_dir.join("secret.age");
        let path = env.home.join("custom.toml");
        let options = AddOptions {
            add_all: false,
            destination: AddDestination::Repository {
                name: "test-repo",
                subdir: Some("dots"),
            },
            policy: ENCRYPT,
            include_root: true,
        };
        let mut missing_keys = env.config.clone();
        missing_keys.repos[0]
            .metadata
            .as_mut()
            .unwrap()
            .encryption_recipients
            .clear();
        let error = add_dotfile(
            &missing_keys,
            &env.db,
            &target.to_string_lossy(),
            &options,
            path.to_str(),
            false,
        )
        .unwrap_err();
        assert!(error.to_string().contains("keys authorize"), "{error:#}");
        assert!(!env.dots_dir.join("secret").exists());
        assert!(!encrypted.exists());

        env.config.save(path.to_str())?;
        let options = AddOptions {
            destination: AddDestination::Choose,
            ..options
        };
        let _menu = MockQueue::new().select_index(0).message_ack().guard();
        add_dotfile(
            &env.config,
            &env.db,
            &target.to_string_lossy(),
            &options,
            path.to_str(),
            false,
        )?;
        assert!(!env.dots_dir.join("secret").exists());
        assert_eq!(
            encryption::decrypt_file_to_bytes(&encrypted, &encryption::load_identities()?)?,
            b"private data"
        );
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn encrypt_rejects_tracked_plaintext_before_fetch_or_picker() -> Result<()> {
        let env = setup_encrypt_test_env();
        let target = env.home.join("secret");
        let source = env.dots_dir.join("secret");
        fs::write(&target, "private data")?;
        fs::write(&source, "old")?;
        for (path, destination) in [
            (&target, AddDestination::Prompt),
            (&target, AddDestination::Choose),
            (&env.home, AddDestination::Prompt),
        ] {
            let options = AddOptions {
                add_all: path.is_dir(),
                destination,
                policy: ENCRYPT,
                include_root: true,
            };
            let error = add_dotfile(
                &env.config,
                &env.db,
                &path.to_string_lossy(),
                &options,
                None,
                false,
            )
            .unwrap_err();
            assert!(error.to_string().contains("ins dot encrypt"), "{error:#}");
            assert_eq!(fs::read_to_string(&source)?, "old");
        }
        Ok(())
    }
}
