//! Git operations for dotfile management
//!
//! This module handles git-related operations for dotfile repositories,
//! including status display, diff functionality, and repository management.

pub mod diff;
pub mod repo_ops;
pub mod status;

// Re-export the main functions
pub use diff::diff_all;
pub use repo_ops::{add_repo, get_dotfile_dir_name, get_repo_name_for_dotfile, update_all};
pub use status::{show_single_file_status, show_status_summary};

#[derive(Default)]
pub struct StatusOptions {
    pub show_all: bool,
    pub show_sources: bool,
    pub include_root: bool,
}

/// Status function that handles both single file and summary display
pub fn status_all(
    cfg: &crate::dot::DotfileConfig,
    path: Option<&str>,
    db: &crate::dot::db::Database,
    options: StatusOptions,
) -> anyhow::Result<()> {
    let all_dotfiles = crate::dot::get_all_dotfiles(cfg, db, options.include_root)?;
    let units = crate::dot::units::get_all_units(cfg, db)?;
    let unit_index = crate::dot::units::build_unit_index(&all_dotfiles, &units, db)?;

    if let Some(path_str) = path {
        show_single_file_status(
            path_str,
            &all_dotfiles,
            cfg,
            db,
            &unit_index,
            &units,
            options,
        )?;
    } else {
        show_status_summary(
            &all_dotfiles,
            cfg,
            db,
            options.show_all,
            options.show_sources,
            &unit_index,
        )?;
    }

    Ok(())
}
