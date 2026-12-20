use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use colored::Colorize;

use crate::dot::config::DotfileConfig;
use crate::dot::git::{StatusOptions, get_dotfile_dir_name, get_repo_name_for_dotfile};
use crate::dot::units::{UnitIndex, build_unit_index, find_units_for_path};
use crate::ui::prelude::*;

use super::{RenderContext, collect_status, get_dotfile_status, json, show_status_summary};

/// Show status for a single file
pub fn show_single_file_status(
    path_str: &str,
    all_dotfiles: &HashMap<PathBuf, crate::dot::Dotfile>,
    cfg: &DotfileConfig,
    db: &crate::dot::db::Database,
    unit_index: &UnitIndex,
    units: &[PathBuf],
    StatusOptions {
        include_root,
        show_all,
        show_sources,
    }: StatusOptions,
) -> Result<()> {
    let target_path = crate::dot::resolve_dotfile_path(path_str, include_root, true)?;
    let home = dirs::home_dir().context("Failed to get home directory")?;

    if target_path.is_dir() {
        let matching: Vec<_> = all_dotfiles
            .iter()
            .filter(|(path, _)| path.starts_with(&target_path))
            .collect();

        if matching.is_empty() {
            match get_output_format() {
                OutputFormat::Json => {
                    let status_data = serde_json::json!({
                        "path": target_path.display().to_string(),
                        "tracked": false,
                        "type": "directory"
                    });
                    emit(
                        Level::Info,
                        "dot.status.directory",
                        "Directory not tracked",
                        Some(status_data),
                    );
                }
                OutputFormat::Text => {
                    println!("{} -> not tracked", target_path.display());
                }
            }
            return Ok(());
        }

        // Directory status should present the unit as a unit and list only
        // the files that actually changed. `show_status_summary` already does
        // this for the global status; reuse it with a directory-scoped view.
        let filtered: HashMap<PathBuf, crate::dot::Dotfile> = matching
            .into_iter()
            .map(|(path, dotfile)| (path.clone(), dotfile.clone()))
            .collect();
        let directory_units = find_units_for_path(&target_path, units);
        let filtered_unit_index = build_unit_index(&filtered, &directory_units, db)?;

        match get_output_format() {
            OutputFormat::Json => {
                let report = collect_status(&filtered, cfg, db, &UnitIndex::default());
                let home = dirs::home_dir().context("Failed to get home directory")?;
                let context = RenderContext {
                    home: &home,
                    config: cfg,
                };
                let mut document = json::document(
                    &report,
                    show_all,
                    show_sources,
                    &context,
                    &filtered_unit_index,
                );
                document["path"] = target_path.display().to_string().into();
                document["tracked"] = true.into();
                document["type"] = "directory".into();
                emit(
                    Level::Info,
                    "dot.status.directory",
                    "Directory status",
                    Some(document),
                );
            }
            OutputFormat::Text => {
                let dir_display = crate::dot::display_path(&target_path, false);
                let unit_label = if directory_units
                    .iter()
                    .any(|unit| home.join(unit) == target_path)
                {
                    " (unit)"
                } else {
                    ""
                };
                println!("{}{}", dir_display.bold(), unit_label);
                show_status_summary(
                    &filtered,
                    cfg,
                    db,
                    show_all,
                    show_sources,
                    &filtered_unit_index,
                )?;
            }
        }

        return Ok(());
    }

    match get_output_format() {
        OutputFormat::Json => {
            if let Some(dotfile) = all_dotfiles.get(&target_path) {
                let repo_name = get_repo_name_for_dotfile(dotfile, cfg);
                let dotfile_dir = get_dotfile_dir_name(dotfile, cfg);
                let status = get_dotfile_status(dotfile, db, unit_index);
                let unit_details = unit_index
                    .unit_statuses_for_target(&target_path)
                    .into_iter()
                    .map(|unit_status| {
                        let unit_display = format!("~/{}", unit_status.unit_path.display());
                        let modified_display: Vec<_> = unit_status
                            .modified_files
                            .iter()
                            .map(|path| {
                                let relative_path = path.strip_prefix(&home).unwrap_or(path);
                                format!("~/{}", relative_path.display())
                            })
                            .collect();
                        serde_json::json!({
                            "path": unit_display,
                            "modified_files": modified_display,
                            "modified": !unit_status.modified_files.is_empty()
                        })
                    })
                    .collect::<Vec<_>>();
                let mut status_data = serde_json::json!({
                    "path": target_path.display().to_string(),
                    "status": status,
                    "source": dotfile.source_path.display().to_string(),
                    "repo": repo_name.as_str(),
                    "dotfile_dir": dotfile_dir,
                    "tracked": true
                });
                status_data["units"] = serde_json::Value::Array(unit_details);
                emit(
                    Level::Info,
                    "dot.status.file",
                    "File status",
                    Some(status_data),
                );
            } else {
                let status_data = serde_json::json!({
                    "path": target_path.display().to_string(),
                    "tracked": false
                });
                emit(
                    Level::Info,
                    "dot.status.file",
                    "File not tracked",
                    Some(status_data),
                );
            }
        }
        OutputFormat::Text => {
            if let Some(dotfile) = all_dotfiles.get(&target_path) {
                let repo_name = get_repo_name_for_dotfile(dotfile, cfg);
                let dotfile_dir = get_dotfile_dir_name(dotfile, cfg);

                // Check for override
                let override_indicator =
                    if let Ok(overrides) = crate::dot::override_config::OverrideConfig::load() {
                        if overrides.get_override(&target_path).is_some() {
                            " [override]"
                        } else {
                            ""
                        }
                    } else {
                        ""
                    };

                println!(
                    "{} -> {}",
                    target_path.display(),
                    get_dotfile_status(dotfile, db, unit_index)
                );
                println!("  Source: {}", dotfile.source_path.display());
                println!("  Repo: {repo_name} ({dotfile_dir}){override_indicator}");

                let unit_statuses = unit_index.unit_statuses_for_target(&target_path);
                if !unit_statuses.is_empty() {
                    println!("  Units:");
                    for unit_status in unit_statuses {
                        let unit_display = format!("~/{}", unit_status.unit_path.display());
                        if unit_status.modified_files.is_empty() {
                            println!("    {} (clean)", unit_display.green());
                            continue;
                        }

                        println!(
                            "    {} (modified files: {})",
                            unit_display.yellow(),
                            unit_status.modified_files.len()
                        );
                        for path in unit_status.modified_files {
                            let relative_path = path.strip_prefix(&home).unwrap_or(&path);
                            let tilde_path = format!("~/{}", relative_path.display());
                            println!("      - {}", tilde_path.yellow());
                        }
                    }
                }
            } else {
                println!("{} -> not tracked", target_path.display());
            }
        }
    }

    Ok(())
}
