use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::deps::FZF;
use crate::common::package::{
    Dependency, InstallResult, PackageDefinition, PackageManager, ensure_all,
};
use crate::common::requirements::DependencyProbe;
use crate::menu_utils::{
    FilePickerScope, FzfWrapper, HeaderBuilder, MenuCursor, PathInputBuilder, PathInputSelection,
    TextEditOutcome, TextEditPrompt, prompt_text_edit,
};
use crate::ui::catppuccin::colors;
use crate::ui::nerd_font::NerdFont;
use crate::ui::prelude::{Level, emit};

use super::cli::{ConfigCommands, ResolvethingCommands};
use super::config::{ResolvedScanDir, ResolvethingConfig, ScanDir, format_path};
use super::conflicts::{ConflictChoice, ConflictResolution, scan_conflicts};
use super::duplicates::{
    AutoResolution, DuplicateChoice, DuplicateGroup, GroupPlan, SkipReason, scan_duplicates,
};
use super::menu::resolvething_menu;
use super::utils::{editor_command, plain_editor_command};

static FCLONES_DEP: Dependency = Dependency {
    name: "fclones",
    packages: &[
        PackageDefinition::new("fclones", PackageManager::Apk),
        PackageDefinition::new("fclones", PackageManager::Pacman),
        PackageDefinition::new("fclones", PackageManager::Cargo),
    ],
    probes: &[DependencyProbe::WhichSucceeds("fclones")],
};

pub fn handle_resolvething_command(command: ResolvethingCommands, debug: bool) -> Result<()> {
    match command {
        ResolvethingCommands::Duplicates {
            dir,
            no_auto,
            show_ignored,
            dry_run,
        } => {
            let scan_dirs = resolve_scan_dirs(dir.as_deref())?;
            for scan_dir in &scan_dirs {
                resolve_duplicates(scan_dir, no_auto, show_ignored, dry_run)?;
            }
            Ok(())
        }
        ResolvethingCommands::Conflicts { dir, dry_run } => {
            let scan_dirs = resolve_scan_dirs(dir.as_deref())?;
            for scan_dir in &scan_dirs {
                resolve_conflicts(scan_dir, dry_run)?;
            }
            Ok(())
        }
        ResolvethingCommands::All {
            dir,
            no_auto,
            show_ignored,
            dry_run,
        } => {
            let scan_dirs = resolve_scan_dirs(dir.as_deref())?;
            for scan_dir in &scan_dirs {
                resolve_duplicates(scan_dir, no_auto, show_ignored, dry_run)?;
                resolve_conflicts(scan_dir, dry_run)?;
            }
            Ok(())
        }
        ResolvethingCommands::Menu { gui } => {
            if gui {
                return crate::common::terminal::launch_menu_in_terminal(
                    "resolvething",
                    "Resolvething",
                    &[],
                    debug,
                );
            }
            ensure_menu_dependencies()?;
            resolvething_menu(debug)
        }
        ResolvethingCommands::Config { command } => match command.unwrap_or(ConfigCommands::Show) {
            ConfigCommands::Show => show_config(),
            ConfigCommands::Edit => edit_config(),
        },
    }
}

/// Resolve which scan dirs to operate on for a CLI invocation.
pub fn resolve_scan_dirs(dir_override: Option<&str>) -> Result<Vec<ResolvedScanDir>> {
    let config = ResolvethingConfig::load()?;
    if let Some(raw) = dir_override {
        let resolved = config.resolved_scan_dir_for_override(raw)?;
        return Ok(vec![resolved]);
    }
    let resolved = config.resolved_scan_dirs()?;
    if resolved.is_empty() {
        bail!(
            "No scan directories configured. Add one with `ins resolvething menu` or edit {}",
            ResolvethingConfig::config_path()?.display()
        );
    }
    Ok(resolved)
}

pub fn resolve_duplicates(
    scan_dir: &ResolvedScanDir,
    no_auto: bool,
    show_ignored: bool,
    dry_run: bool,
) -> Result<()> {
    ensure_duplicate_dependencies()?;

    if !scan_dir.path.exists() {
        bail!("Scan directory does not exist: {}", scan_dir.path.display());
    }

    let groups = scan_duplicates(&scan_dir.path)?;
    if groups.is_empty() {
        emit(
            Level::Success,
            "resolvething.duplicates.none",
            &format!(
                "{} No duplicate groups found in {}",
                char::from(NerdFont::Check),
                format_path(&scan_dir.path)
            ),
            None,
        );
        return Ok(());
    }

    let mut stats = DuplicateStats::default();
    let mut ignored_groups: Vec<&DuplicateGroup> = Vec::new();
    let mut cursor = MenuCursor::new();

    for (index, group) in groups.iter().enumerate() {
        match group.plan(no_auto) {
            GroupPlan::Auto(action) => {
                stats.auto_resolved += 1;
                emit_auto_resolution(&action, dry_run);
                if !dry_run {
                    stats.removed_files += group.apply_resolution(&action)?;
                } else {
                    stats.removed_files += action.trash_count();
                }
            }
            GroupPlan::Manual { auto_keep } => {
                if dry_run {
                    emit(
                        Level::Info,
                        "resolvething.duplicates.manual.dry_run",
                        &format!(
                            "{} Would prompt for manual selection ({} files)",
                            char::from(NerdFont::Info),
                            group.files.len()
                        ),
                        None,
                    );
                    stats.skipped += 1;
                } else {
                    let keep = select_duplicate_keep(group, index + 1, groups.len(), &mut cursor)?;
                    if let Some(keep_path) = keep {
                        let mut keep_list = vec![keep_path];
                        keep_list.extend(auto_keep);
                        let resolution = group.resolution_for_keep(keep_list)?;
                        stats.removed_files += group.apply_resolution(&resolution)?;
                    } else {
                        stats.skipped += 1;
                    }
                }
            }
            GroupPlan::Skip(SkipReason::IgnoredFolder) => {
                ignored_groups.push(group);
            }
            GroupPlan::Skip(SkipReason::Singleton) => {
                // Degenerate group with fewer than 2 files — nothing to do.
                // Not counted in any summary bucket; not shown in --show-ignored.
            }
        }
    }

    report_duplicates(
        scan_dir,
        &groups,
        &ignored_groups,
        stats,
        show_ignored,
        dry_run,
    );

    Ok(())
}

#[derive(Default)]
struct DuplicateStats {
    removed_files: usize,
    auto_resolved: usize,
    skipped: usize,
}

fn emit_auto_resolution(action: &AutoResolution, dry_run: bool) {
    for path in action.keep() {
        emit(
            Level::Info,
            "resolvething.duplicates.auto.keep",
            &format!(
                "{} Keeping {}",
                char::from(NerdFont::Check),
                format_path(path)
            ),
            None,
        );
    }
    for path in action.trash() {
        emit(
            Level::Info,
            "resolvething.duplicates.auto",
            &format!(
                "{} {} duplicate {}",
                char::from(NerdFont::Trash),
                if dry_run { "Would trash" } else { "Trashing" },
                format_path(path)
            ),
            None,
        );
    }
}

fn report_duplicates(
    scan_dir: &ResolvedScanDir,
    groups: &[DuplicateGroup],
    ignored_groups: &[&DuplicateGroup],
    stats: DuplicateStats,
    show_ignored: bool,
    dry_run: bool,
) {
    if show_ignored && !ignored_groups.is_empty() {
        emit(
            Level::Info,
            "resolvething.duplicates.ignored.header",
            &format!(
                "{} {} ignored duplicate group(s) in {}:",
                char::from(NerdFont::Info),
                ignored_groups.len(),
                format_path(&scan_dir.path)
            ),
            None,
        );
        for (i, group) in ignored_groups.iter().enumerate() {
            emit(
                Level::Info,
                "resolvething.duplicates.ignored.group",
                &format!("  Group {}:", i + 1),
                None,
            );
            for entry in &group.files {
                emit(
                    Level::Info,
                    "resolvething.duplicates.ignored.file",
                    &format!("    - {}", format_path(&entry.path)),
                    None,
                );
            }
        }
    }

    let ignored_hint = if !show_ignored && !ignored_groups.is_empty() {
        " (re-run with --show-ignored to list them)"
    } else {
        ""
    };

    let dry_run_suffix = if dry_run { " [dry run]" } else { "" };
    emit(
        Level::Success,
        "resolvething.duplicates.complete",
        &format!(
            "{} {}{}: {} groups, {} auto-resolved, {} skipped, {} ignored{}, {} files {}",
            char::from(NerdFont::Check),
            format_path(&scan_dir.path),
            dry_run_suffix,
            groups.len(),
            stats.auto_resolved,
            stats.skipped,
            ignored_groups.len(),
            ignored_hint,
            stats.removed_files,
            if dry_run {
                "would be trashed"
            } else {
                "trashed"
            },
        ),
        None,
    );
}

pub fn resolve_conflicts(scan_dir: &ResolvedScanDir, dry_run: bool) -> Result<()> {
    if !scan_dir.path.exists() {
        bail!("Scan directory does not exist: {}", scan_dir.path.display());
    }

    let mut conflicts = scan_conflicts(&scan_dir.path, &scan_dir.extensions)?;
    conflicts.retain(|conflict| conflict.is_valid());

    if conflicts.is_empty() {
        emit(
            Level::Success,
            "resolvething.conflicts.none",
            &format!(
                "{} No resolvable Syncthing conflicts found in {}",
                char::from(NerdFont::Check),
                format_path(&scan_dir.path)
            ),
            None,
        );
        return Ok(());
    }

    if dry_run {
        emit(
            Level::Info,
            "resolvething.conflicts.dry_run",
            &format!(
                "{} {} conflict(s) would need resolution in {} [dry run]:",
                char::from(NerdFont::Info),
                conflicts.len(),
                format_path(&scan_dir.path)
            ),
            None,
        );
        for conflict in &conflicts {
            emit(
                Level::Info,
                "resolvething.conflicts.dry_run.item",
                &format!(
                    "  {} {}  vs  {}",
                    char::from(NerdFont::GitCompare),
                    format_path(&conflict.modified),
                    format_path(&conflict.original),
                ),
                None,
            );
        }
        return Ok(());
    }

    ensure_menu_dependencies()?;
    let config = ResolvethingConfig::load()?;

    // Build and validate the diff editor once, before any resolution, so a
    // missing or misconfigured editor fails fast instead of producing a
    // warning per conflict.
    let editor = editor_command(config.editor_command.as_deref())?;
    ensure_editor_available(&editor)?;

    let mut resolved = 0usize;
    let mut unresolved = 0usize;
    let mut skipped = 0usize;
    let mut cursor = MenuCursor::new();

    loop {
        if conflicts.is_empty() {
            break;
        }

        let choice = select_conflict_choice(&conflicts, &scan_dir.path, &mut cursor)?;
        let Some(choice) = choice else {
            break;
        };

        match choice {
            ConflictChoice::Resolve(conflict) => {
                tally_conflict_resolution(
                    conflict.resolve(config.editor_command.as_deref()),
                    &conflict,
                    &mut resolved,
                    &mut unresolved,
                    &mut skipped,
                );
            }
            ConflictChoice::ResolveAll => {
                for conflict in conflicts.clone() {
                    tally_conflict_resolution(
                        conflict.resolve(config.editor_command.as_deref()),
                        &conflict,
                        &mut resolved,
                        &mut unresolved,
                        &mut skipped,
                    );
                }
            }
            ConflictChoice::Close => break,
        }

        conflicts = scan_conflicts(&scan_dir.path, &scan_dir.extensions)?;
        conflicts.retain(|conflict| conflict.is_valid());
    }

    emit(
        Level::Success,
        "resolvething.conflicts.complete",
        &format!(
            "{} {}: {} resolved, {} unresolved, {} skipped",
            char::from(NerdFont::Check),
            format_path(&scan_dir.path),
            resolved,
            unresolved,
            skipped
        ),
        None,
    );

    Ok(())
}

pub fn show_config() -> Result<()> {
    let config_path = ResolvethingConfig::config_path()?;
    let contents = std::fs::read_to_string(&config_path)
        .with_context(|| format!("reading {}", config_path.display()))?;
    print!("{contents}");
    Ok(())
}

pub fn edit_config() -> Result<()> {
    let path = ResolvethingConfig::config_path()?;
    let config = ResolvethingConfig::load()?;
    let mut command = plain_editor_command(config.editor_command.as_deref())?;
    command.arg(&path);
    command
        .status()
        .with_context(|| format!("launching editor for {}", path.display()))?;
    Ok(())
}

pub fn add_scan_directory() -> Result<bool> {
    let mut config = ResolvethingConfig::load()?;

    let mut builder = PathInputBuilder::new()
        .header(HeaderBuilder::new(NerdFont::Folder, "Add a scan directory").build())
        .manual_prompt(format!(
            "{} Enter the directory to scan",
            char::from(NerdFont::Edit)
        ))
        .scope(FilePickerScope::Directories)
        .picker_hint(format!(
            "{} Pick a directory Syncthing writes into",
            char::from(NerdFont::Info)
        ))
        .manual_option_label(format!(
            "{} Type an exact directory",
            char::from(NerdFont::Edit)
        ))
        .picker_option_label(format!(
            "{} Browse and choose a directory",
            char::from(NerdFont::FolderOpen)
        ));

    if let Some(home) = dirs::home_dir() {
        builder = builder.start_dir(home);
    }

    let selection = builder.choose()?;
    let chosen = match selection {
        PathInputSelection::Manual(input) => super::config::expand_path(&input)?,
        PathInputSelection::Picker(path) | PathInputSelection::WinePrefix(path) => path,
        PathInputSelection::Cancelled => return Ok(false),
    };

    if config.scan_dirs.iter().any(|entry| entry.path == chosen) {
        FzfWrapper::message(&format!(
            "{} is already configured as a scan directory.",
            format_path(&chosen)
        ))?;
        return Ok(false);
    }

    config.scan_dirs.push(ScanDir::new(chosen.clone()));
    config.save()?;

    emit(
        Level::Success,
        "resolvething.config.scan_dir_added",
        &format!(
            "{} Added scan directory {}",
            char::from(NerdFont::Check),
            format_path(&chosen)
        ),
        None,
    );

    Ok(true)
}

pub fn remove_scan_directory(index: usize) -> Result<bool> {
    let mut config = ResolvethingConfig::load()?;
    if index >= config.scan_dirs.len() {
        return Ok(false);
    }
    let removed = config.scan_dirs.remove(index);
    config.save()?;
    emit(
        Level::Success,
        "resolvething.config.scan_dir_removed",
        &format!(
            "{} Removed scan directory {}",
            char::from(NerdFont::Check),
            format_path(&removed.path)
        ),
        None,
    );
    Ok(true)
}

pub fn change_scan_directory_path(index: usize) -> Result<bool> {
    let mut config = ResolvethingConfig::load()?;
    let current = config
        .scan_dirs
        .get(index)
        .map(|entry| entry.path.clone())
        .ok_or_else(|| anyhow::anyhow!("scan_dir index {} out of range", index))?;

    let builder = PathInputBuilder::new()
        .header(HeaderBuilder::new(NerdFont::Folder, "Change scan directory path").build())
        .manual_prompt(format!(
            "{} Enter the new directory",
            char::from(NerdFont::Edit)
        ))
        .scope(FilePickerScope::Directories)
        .start_dir(current.clone())
        .manual_option_label(format!(
            "{} Type an exact directory",
            char::from(NerdFont::Edit)
        ))
        .picker_option_label(format!(
            "{} Browse and choose a directory",
            char::from(NerdFont::FolderOpen)
        ));

    let selection = builder.choose()?;
    let chosen = match selection {
        PathInputSelection::Manual(input) => super::config::expand_path(&input)?,
        PathInputSelection::Picker(path) | PathInputSelection::WinePrefix(path) => path,
        PathInputSelection::Cancelled => return Ok(false),
    };

    config.scan_dirs[index].path = chosen.clone();
    config.save()?;

    emit(
        Level::Success,
        "resolvething.config.scan_dir_path",
        &format!(
            "{} Scan directory updated to {}",
            char::from(NerdFont::Check),
            format_path(&chosen)
        ),
        None,
    );

    Ok(true)
}

pub fn configure_scan_directory_extensions(index: usize) -> Result<bool> {
    let mut config = ResolvethingConfig::load()?;
    let entry = config
        .scan_dirs
        .get(index)
        .ok_or_else(|| anyhow::anyhow!("scan_dir index {} out of range", index))?;

    let current = if entry.extensions.is_empty() {
        None
    } else {
        Some(entry.extensions.join(", "))
    };

    let outcome = prompt_text_edit(
        TextEditPrompt::new("Conflict Extensions", current.as_deref())
            .header(format!(
                "Conflict file extensions for {}\nLeave empty to scan every plain text file.",
                format_path(&entry.path)
            ))
            .ghost("e.g. md,json,txt"),
    )?;

    match outcome {
        TextEditOutcome::Updated(value) => {
            let raw: Vec<String> = value
                .as_deref()
                .unwrap_or("")
                .split(',')
                .map(|item| item.to_string())
                .collect();
            let parsed = super::config::normalize_extensions(&raw);
            config.scan_dirs[index].extensions = parsed.clone();
            config.save()?;
            let label = if parsed.is_empty() {
                "all text files".to_string()
            } else {
                parsed.join(", ")
            };
            emit(
                Level::Success,
                "resolvething.config.scan_dir_extensions",
                &format!(
                    "{} Conflict extensions for {} set to {}",
                    char::from(NerdFont::Check),
                    format_path(&config.scan_dirs[index].path),
                    label
                ),
                None,
            );
            Ok(true)
        }
        TextEditOutcome::Unchanged | TextEditOutcome::Cancelled => Ok(false),
    }
}

fn ensure_editor_available(editor: &Command) -> Result<()> {
    let program = editor.get_program();
    let available = if Path::new(program).components().count() > 1 {
        Path::new(program).is_file()
    } else {
        which::which(program).is_ok()
    };
    if !available {
        bail!(
            "diff editor not found: {}. Install it or set EDITOR.",
            program.to_string_lossy()
        );
    }
    Ok(())
}

fn tally_conflict_resolution(
    resolution: Result<ConflictResolution>,
    conflict: &super::conflicts::Conflict,
    resolved: &mut usize,
    unresolved: &mut usize,
    skipped: &mut usize,
) {
    match resolution {
        Ok(ConflictResolution::Resolved) => *resolved += 1,
        Ok(ConflictResolution::Unresolved) => *unresolved += 1,
        Ok(ConflictResolution::SkippedInvalid) => *skipped += 1,
        // A single conflict failing must not abort the rest of the run; it
        // counts as unresolved so the summary stays accurate.
        Err(err) => {
            *unresolved += 1;
            emit(
                Level::Warn,
                "resolvething.conflicts.failed",
                &format!(
                    "{} Failed to resolve {}: {err:#}",
                    char::from(NerdFont::Warning),
                    format_path(&conflict.modified)
                ),
                None,
            );
        }
    }
}

fn check_install_result(result: InstallResult, declined_msg: &str) -> Result<()> {
    match result {
        InstallResult::Installed | InstallResult::AlreadyInstalled => Ok(()),
        InstallResult::Declined => bail!("{}", declined_msg),
        InstallResult::NotAvailable { hint, .. } => bail!("missing dependency: {hint}"),
        InstallResult::Failed { reason } => bail!("dependency installation failed: {reason}"),
    }
}

fn ensure_duplicate_dependencies() -> Result<()> {
    check_install_result(
        ensure_all(&[&FZF, &FCLONES_DEP])?.result,
        "dependency installation cancelled",
    )
}

fn ensure_menu_dependencies() -> Result<()> {
    check_install_result(ensure_all(&[&FZF])?.result, "fzf installation cancelled")
}

fn select_duplicate_keep(
    group: &DuplicateGroup,
    index: usize,
    total: usize,
    cursor: &mut MenuCursor,
) -> Result<Option<PathBuf>> {
    let mut entries: Vec<DuplicateChoice> = group
        .files
        .iter()
        .cloned()
        .map(DuplicateChoice::Keep)
        .collect();
    entries.push(DuplicateChoice::Skip);

    let mut builder = FzfWrapper::builder()
        .header(
            HeaderBuilder::new(NerdFont::File, "Duplicate Group")
                .status(
                    NerdFont::Info,
                    format!("Group {index} of {total}"),
                    colors::BLUE,
                )
                .build(),
        )
        .prompt("Keep")
        .responsive_layout();

    if let Some(initial_index) = cursor.initial_index(&entries) {
        builder = builder.initial_index(initial_index);
    }

    match builder.items(entries.clone()).select_one()? {
        crate::menu_utils::DialogOutcome::Submitted(choice) => {
            cursor.update(&choice, &entries);
            match choice {
                DuplicateChoice::Keep(file) => Ok(Some(file.path)),
                DuplicateChoice::Skip => Ok(None),
            }
        }
        crate::menu_utils::DialogOutcome::Cancelled => Ok(None),
    }
}

fn select_conflict_choice(
    conflicts: &[super::conflicts::Conflict],
    scan_dir: &Path,
    cursor: &mut MenuCursor,
) -> Result<Option<ConflictChoice>> {
    let mut entries = Vec::with_capacity(conflicts.len() + 2);
    entries.push(ConflictChoice::ResolveAll);
    entries.extend(conflicts.iter().cloned().map(ConflictChoice::Resolve));
    entries.push(ConflictChoice::Close);

    let mut builder = FzfWrapper::builder()
        .header(
            HeaderBuilder::new(NerdFont::GitCompare, "Syncthing Conflicts")
                .field("Directory", format_path(scan_dir))
                .build(),
        )
        .prompt("Resolve")
        .responsive_layout();

    if let Some(index) = cursor.initial_index(&entries) {
        builder = builder.initial_index(index);
    }

    match builder.items(entries.clone()).select_one()? {
        crate::menu_utils::DialogOutcome::Submitted(choice) => {
            cursor.update(&choice, &entries);
            Ok(Some(choice))
        }
        crate::menu_utils::DialogOutcome::Cancelled => Ok(None),
    }
}
