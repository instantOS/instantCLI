use crate::common::deps::DELTA;
use crate::common::package::{InstallResult, ResolvedCommand};
use crate::dot::config::DotfileConfig;
use crate::dot::git::status::get_dotfile_status;
use crate::dot::git::{get_dotfile_dir_name, get_repo_name_for_dotfile, status::DotFileStatus};
use crate::ui::prelude::*;
use anyhow::{Context, Result};
use colored::*;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn diff_all(
    cfg: &DotfileConfig,
    path: Option<&str>,
    db: &crate::dot::db::Database,
    include_root: bool,
) -> Result<()> {
    let all_dotfiles = crate::dot::get_all_dotfiles(cfg, db, include_root)?;

    if let Some(path_str) = path {
        show_path_diff(path_str, &all_dotfiles, cfg, db)?;
    } else {
        show_all_diffs(&all_dotfiles, cfg, db)?;
    }

    Ok(())
}

pub fn show_path_diff(
    path_str: &str,
    all_dotfiles: &HashMap<PathBuf, crate::dot::Dotfile>,
    cfg: &DotfileConfig,
    db: &crate::dot::db::Database,
) -> Result<()> {
    let target_path = crate::dot::resolve_dotfile_path(path_str, false, true)?;

    if target_path.is_dir() {
        diff_directory(target_path.as_path(), all_dotfiles, cfg, db)
    } else {
        diff_file(&target_path, all_dotfiles, db)
    }
}

fn diff_directory(
    target_dir: &Path,
    all_dotfiles: &HashMap<PathBuf, crate::dot::Dotfile>,
    cfg: &DotfileConfig,
    db: &crate::dot::db::Database,
) -> Result<()> {
    let mut matching: Vec<_> = all_dotfiles
        .iter()
        .filter(|(path, _)| path.starts_with(target_dir))
        .collect();

    if matching.is_empty() {
        println!("{} -> not tracked", target_dir.display());
        return Ok(());
    }

    matching.sort_by_key(|(a, _)| a.as_path());

    let home = dirs::home_dir().context("Failed to get home directory")?;
    let relative_dir = target_dir.strip_prefix(&home).unwrap_or(target_dir);
    let tilde_dir = format!("~/{}", relative_dir.display());
    println!("{}", tilde_dir.as_str().yellow().bold());

    let mut showed_diff = false;

    for (path, dotfile) in matching {
        let status = get_dotfile_status(dotfile, db, &crate::dot::units::UnitIndex::default());

        if matches!(status, DotFileStatus::Clean) {
            continue;
        }

        showed_diff = true;

        let relative_path = path.strip_prefix(&home).unwrap_or(path);
        let tilde_path = format!("~/{}", relative_path.display());
        let repo_name = get_repo_name_for_dotfile(dotfile, cfg);
        let dotfile_dir = get_dotfile_dir_name(dotfile, cfg);

        println!(
            "  {} ({})",
            tilde_path,
            format!("{}: {}", repo_name, dotfile_dir).dimmed()
        );
        show_dotfile_diff(dotfile)?;
        println!();
    }

    if !showed_diff {
        println!(
            "  {} No modified or outdated dotfiles under {}",
            char::from(NerdFont::Check).to_string().green(),
            tilde_dir
        );
    }

    Ok(())
}

fn diff_file(
    target_path: &PathBuf,
    all_dotfiles: &HashMap<PathBuf, crate::dot::Dotfile>,
    db: &crate::dot::db::Database,
) -> Result<()> {
    if let Some(dotfile) = all_dotfiles.get(target_path) {
        let status = get_dotfile_status(dotfile, db, &crate::dot::units::UnitIndex::default());

        match status {
            DotFileStatus::Clean => {
                let home = dirs::home_dir().context("Failed to get home directory")?;
                let relative_path = target_path.strip_prefix(&home).unwrap_or(target_path);
                let tilde_path = format!("~/{}", relative_path.display());
                println!(
                    "{} {} is unmodified",
                    char::from(NerdFont::Check).to_string().green(),
                    tilde_path.green()
                );
            }
            DotFileStatus::Modified
            | DotFileStatus::Outdated
            | DotFileStatus::IdentityRequired
            | DotFileStatus::EncryptedError => {
                show_dotfile_diff(dotfile)?;
            }
        }
    } else {
        println!("{} -> not tracked", target_path.display());
    }

    Ok(())
}

pub fn show_all_diffs(
    all_dotfiles: &HashMap<PathBuf, crate::dot::Dotfile>,
    cfg: &DotfileConfig,
    db: &crate::dot::db::Database,
) -> Result<()> {
    let report = crate::dot::git::status::collect_status(
        all_dotfiles,
        cfg,
        db,
        &crate::dot::units::UnitIndex::default(),
    );

    let files_by_status = &report.files_by_status;
    let modified_count = files_by_status
        .get(&DotFileStatus::Modified)
        .map_or(0, |v| v.len());
    let outdated_count = files_by_status
        .get(&DotFileStatus::Outdated)
        .map_or(0, |v| v.len());

    if modified_count == 0 && outdated_count == 0 {
        println!(
            "{} {}",
            char::from(NerdFont::Check).to_string().green(),
            "All dotfiles are clean and up to date!".green()
        );
        return Ok(());
    }

    // Show modified files
    if let Some(modified_files) = files_by_status.get(&DotFileStatus::Modified)
        && !modified_files.is_empty()
    {
        println!("{}", " Modified files:".yellow().bold());
        for file_info in modified_files {
            let home = dirs::home_dir().context("Failed to get home directory")?;
            let relative_path = file_info
                .target_path
                .strip_prefix(&home)
                .unwrap_or(&file_info.target_path);
            let tilde_path = format!("~/{}", relative_path.display());
            println!(
                "  {} ({})",
                tilde_path,
                format!("{}: {}", file_info.repo_name, file_info.dotfile_dir).dimmed()
            );
            show_dotfile_diff(&file_info.dotfile)?;
            println!();
        }
    }

    // Show outdated files
    if let Some(outdated_files) = files_by_status.get(&DotFileStatus::Outdated)
        && !outdated_files.is_empty()
    {
        println!("{}", "Outdated files:".blue().bold());
        for file_info in outdated_files {
            let home = dirs::home_dir().context("Failed to get home directory")?;
            let relative_path = file_info
                .target_path
                .strip_prefix(&home)
                .unwrap_or(&file_info.target_path);
            let tilde_path = format!("~/{}", relative_path.display());
            println!(
                "  {} ({})",
                tilde_path,
                format!("{}: {}", file_info.repo_name, file_info.dotfile_dir).dimmed()
            );
            show_dotfile_diff(&file_info.dotfile)?;
            println!();
        }
    }

    Ok(())
}

fn show_dotfile_diff(dotfile: &crate::dot::Dotfile) -> Result<()> {
    let outcome = DELTA.ensure()?;
    match &outcome.result {
        InstallResult::Installed | InstallResult::AlreadyInstalled => {}
        InstallResult::Declined => anyhow::bail!("delta installation cancelled"),
        InstallResult::NotAvailable { hint, .. } => anyhow::bail!("missing dependency: {hint}"),
        InstallResult::Failed { reason } => anyhow::bail!("delta installation failed: {reason}"),
    }
    let delta = outcome
        .command(&DELTA)
        .ok_or_else(|| anyhow::anyhow!("delta dependency did not resolve a command"))?;
    show_delta_diff(dotfile, delta)
}

fn show_delta_diff(dotfile: &crate::dot::Dotfile, delta: &ResolvedCommand) -> Result<()> {
    if !dotfile.source_path.exists() && !dotfile.target_path.exists() {
        println!("  {}", "Both source and target files are missing".red());
        return Ok(());
    }

    if !dotfile.source_path.exists() {
        println!(
            "  {} was removed from repository",
            dotfile.target_path.display().to_string().red()
        );
        return Ok(());
    }

    if !dotfile.target_path.exists() {
        println!(
            "  {} has not been applied yet",
            dotfile.target_path.display().to_string().blue()
        );
        return Ok(());
    }

    let source_temp;
    let source_for_diff: &Path = if dotfile.kind == crate::dot::dotfile::SourceKind::Age {
        let identities = match crate::dot::encryption::load_identities() {
            Ok(identities) => identities,
            Err(err) => {
                let reason = crate::dot::encryption::classify_encrypted_failure(&err);
                println!(
                    "  {} encrypted source unavailable ({}): {}",
                    crate::ui::nerd_font::NerdFont::ShieldAlert
                        .to_string()
                        .yellow(),
                    reason.label(),
                    err
                );
                return Ok(());
            }
        };
        let plaintext = match crate::dot::encryption::decrypt_file_to_bytes(
            &dotfile.source_path,
            &identities,
        ) {
            Ok(plaintext) => plaintext,
            Err(err) => {
                let reason = crate::dot::encryption::classify_encrypted_failure(&err);
                println!(
                    "  {} encrypted source unavailable ({}): {}",
                    crate::ui::nerd_font::NerdFont::ShieldAlert
                        .to_string()
                        .yellow(),
                    reason.label(),
                    err
                );
                return Ok(());
            }
        };
        source_temp = tempfile::Builder::new()
            .prefix("ins-dot-source-")
            .suffix(".plaintext")
            .tempfile()?;
        source_temp.as_file().write_all(&plaintext)?;
        source_temp.path()
    } else {
        &dotfile.source_path
    };

    // Check if files are binary
    if is_binary_file(source_for_diff)? || is_binary_file(&dotfile.target_path)? {
        println!("  {}", "Binary files differ".yellow());
        return Ok(());
    }

    // Use delta for direct file comparison (not git mode)
    let mut child = delta
        .command()
        .arg(source_for_diff)
        .arg(&dotfile.target_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;

    // Read and print output in real-time
    if let Some(stdout) = child.stdout.take() {
        use std::io::{BufRead, BufReader};
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(line) => println!("  {line}"),
                Err(e) => eprintln!("  Error reading delta output: {e}"),
            }
        }
    }

    // Wait for the process to complete
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.trim().is_empty() {
            eprintln!("  Delta error: {stderr}");
        }
    }

    Ok(())
}

fn is_binary_file(path: &Path) -> Result<bool> {
    use std::fs::File;
    use std::io::Read;

    let mut file = File::open(path)?;
    let mut buffer = [0; 1024];
    let bytes_read = file.read(&mut buffer)?;

    // Check for null bytes in the first buffer
    Ok(buffer[..bytes_read].contains(&0))
}
