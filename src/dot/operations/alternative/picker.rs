//! FZF picker types and selection logic for alternatives.

use std::sync::Arc;

use crate::dot::override_config::DotfileSource;
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::FzfSelectable;
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::prelude::NerdFont;
use crate::ui::preview::PreviewBuilder;

use super::discovery::DiscoveredDotfile;

/// A source option in the picker.
#[derive(Clone)]
pub struct SourceOption {
    pub source: DotfileSource,
    pub is_current: bool,
    pub exists: bool,
}

impl FzfSelectable for SourceOption {
    fn fzf_display_text(&self) -> String {
        let current = if self.is_current { " (current)" } else { "" };
        let status = if self.exists { "" } else { " [new]" };
        format!(
            "{} / {}{}{}",
            self.source.repo_name, self.source.subdir_name, current, status
        )
    }

    fn fzf_key(&self) -> String {
        format!("{}:{}", self.source.repo_name, self.source.subdir_name)
    }
}

/// Menu item for destination selection (--create flow).
#[derive(Clone)]
pub enum CreateMenuItem {
    /// Select existing destination.
    Destination(SourceOption),
    /// Add a new dotfile subdir to a repo.
    AddSubdir {
        repo_name: String,
        is_root_target: bool,
    },
    /// Clone a new repository.
    CloneRepo,
    /// Cancel.
    Cancel,
}

impl FzfSelectable for CreateMenuItem {
    fn fzf_display_text(&self) -> String {
        match self {
            CreateMenuItem::Destination(item) => {
                let status = if item.exists { "" } else { " [new]" };
                format!(
                    "{} {} / {}{}",
                    format_icon_colored(NerdFont::Folder, colors::MAUVE),
                    item.source.repo_name,
                    item.source.subdir_name,
                    status
                )
            }
            CreateMenuItem::AddSubdir {
                repo_name,
                is_root_target,
            } => {
                format!(
                    "{} {} / <new {}dotfile dir>",
                    format_icon_colored(NerdFont::Plus, colors::GREEN),
                    repo_name,
                    if *is_root_target { "root " } else { "" }
                )
            }
            CreateMenuItem::CloneRepo => {
                format!(
                    "{} Clone new repository...",
                    format_icon_colored(NerdFont::Download, colors::BLUE)
                )
            }
            CreateMenuItem::Cancel => {
                format!(
                    "{} Cancel",
                    format_icon_colored(NerdFont::Cross, colors::OVERLAY0)
                )
            }
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            CreateMenuItem::Destination(item) => {
                format!("{}:{}", item.source.repo_name, item.source.subdir_name)
            }
            CreateMenuItem::AddSubdir { repo_name, .. } => {
                format!("!__add_subdir__:{}", repo_name)
            }
            CreateMenuItem::CloneRepo => "!__clone_repo__".to_string(),
            CreateMenuItem::Cancel => "!__cancel__".to_string(),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        match self {
            CreateMenuItem::Destination(item) => {
                let mut b = PreviewBuilder::new().header(
                    NerdFont::Folder,
                    &format!("{} / {}", item.source.repo_name, item.source.subdir_name),
                );
                if !item.exists {
                    b = b.blank().line(
                        colors::YELLOW,
                        Some(NerdFont::Plus),
                        "File will be created in this location",
                    );
                } else {
                    b = b.blank().line(
                        colors::PEACH,
                        Some(NerdFont::Info),
                        "File already exists here - will set as active source",
                    );
                }
                if item.source.is_root() {
                    b = b.blank().line(
                        colors::TEXT,
                        Some(NerdFont::Info),
                        "Directories ending in '_root' store root-owned dotfiles",
                    );
                }
                b = b.blank().line(
                    colors::TEXT,
                    Some(NerdFont::File),
                    &format!("Path: {}", item.source.source_path.display()),
                );
                FzfPreview::Text(b.build_string())
            }
            CreateMenuItem::AddSubdir {
                repo_name,
                is_root_target,
            } => {
                let mut builder = PreviewBuilder::new()
                    .header(NerdFont::Plus, "Add Dotfile Directory")
                    .blank()
                    .text(&format!(
                        "Create a new dotfile directory in '{}'.",
                        repo_name
                    ))
                    .blank()
                    .text("This will:")
                    .bullet("Create the directory in the repository")
                    .bullet("Add it to instantdots.toml")
                    .bullet("Copy your file there");
                if *is_root_target {
                    builder = builder
                        .blank()
                        .text("Directories ending in '_root' store root-owned dotfiles.")
                        .text("The '_root' suffix will be added automatically.");
                }
                FzfPreview::Text(builder.build_string())
            }
            CreateMenuItem::CloneRepo => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::Download, "Clone Repository")
                    .blank()
                    .text("Clone a new dotfile repository.")
                    .blank()
                    .text("You can enter:")
                    .bullet("A full URL (https://github.com/...)")
                    .bullet("A shorthand (user/repo)")
                    .bullet("A name to create locally")
                    .build_string(),
            ),
            CreateMenuItem::Cancel => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::Cross, "Cancel")
                    .blank()
                    .text("Exit without making changes.")
                    .build_string(),
            ),
        }
    }
}

/// Menu item for alternative selection.
#[derive(Clone)]
pub enum MenuItem {
    Source(SourceOption),
    CreateAlternative,
    RemoveOverride { default_source: DotfileSource },
    Back,
}

impl FzfSelectable for MenuItem {
    fn fzf_display_text(&self) -> String {
        match self {
            MenuItem::Source(item) => {
                let current = if item.is_current { " (current)" } else { "" };
                let status = if item.exists { "" } else { " [new]" };
                format!(
                    "{} {} / {}{}{}",
                    format_icon_colored(NerdFont::Folder, colors::MAUVE),
                    item.source.repo_name,
                    item.source.subdir_name,
                    current,
                    status
                )
            }
            MenuItem::CreateAlternative => {
                format!(
                    "{} Create Alternative...",
                    format_icon_colored(NerdFont::Plus, colors::GREEN)
                )
            }
            MenuItem::RemoveOverride { default_source } => {
                format!(
                    "{} Remove Override -> {} / {}",
                    format_icon_colored(NerdFont::Trash, colors::RED),
                    default_source.repo_name,
                    default_source.subdir_name
                )
            }
            MenuItem::Back => format!("{} Back", format_back_icon()),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            MenuItem::Source(item) => {
                format!("{}:{}", item.source.repo_name, item.source.subdir_name)
            }
            MenuItem::CreateAlternative => "!__create_alternative__".to_string(),
            MenuItem::RemoveOverride { .. } => "!__remove_override__".to_string(),
            MenuItem::Back => "!__back__".to_string(),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        match self {
            MenuItem::Source(item) => {
                let mut b = PreviewBuilder::new().header(
                    NerdFont::Folder,
                    &format!("{} / {}", item.source.repo_name, item.source.subdir_name),
                );
                if item.is_current {
                    b = b.blank().line(
                        colors::GREEN,
                        Some(NerdFont::Check),
                        "Currently selected source",
                    );
                }
                if !item.exists {
                    b = b.blank().line(
                        colors::YELLOW,
                        Some(NerdFont::Plus),
                        "File will be created in this location",
                    );
                }
                b = b.blank().line(
                    colors::TEXT,
                    Some(NerdFont::File),
                    &format!("Path: {}", item.source.source_path.display()),
                );
                FzfPreview::Text(b.build_string())
            }
            MenuItem::CreateAlternative => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::Plus, "Create Alternative")
                    .blank()
                    .text("Add this file to another repository or subdirectory.")
                    .blank()
                    .text("This creates a new alternative source for the file.")
                    .build_string(),
            ),
            MenuItem::RemoveOverride { default_source } => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::Trash, "Remove Override")
                    .blank()
                    .text("Remove the manual override for this file.")
                    .blank()
                    .line(
                        colors::PEACH,
                        Some(NerdFont::ArrowRight),
                        "After removal, the file will be sourced from:",
                    )
                    .indented_line(
                        colors::GREEN,
                        None,
                        &format!(
                            "{} / {}",
                            default_source.repo_name, default_source.subdir_name
                        ),
                    )
                    .blank()
                    .text("This is the default based on repository priority.")
                    .build_string(),
            ),
            MenuItem::Back => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::ArrowLeft, "Back")
                    .blank()
                    .text("Return to previous menu.")
                    .build_string(),
            ),
        }
    }
}

impl FzfSelectable for DiscoveredDotfile {
    fn fzf_display_text(&self) -> String {
        let status = if let Some(override_status) = &self.override_status {
            let status_color = if override_status.exists {
                colors::PEACH
            } else {
                colors::YELLOW
            };
            let label = if override_status.exists {
                "override"
            } else {
                "override missing"
            };
            format!(
                " {} {}: {} / {}",
                format_icon_colored(NerdFont::Star, status_color),
                label,
                override_status.source.repo_name,
                override_status.source.subdir_name
            )
        } else if let Some(default_source) = &self.default_source {
            format!(
                " {} default (no override): {} / {}",
                format_icon_colored(NerdFont::Check, colors::GREEN),
                default_source.repo_name,
                default_source.subdir_name
            )
        } else {
            format!(
                " {} no active default",
                format_icon_colored(NerdFont::Warning, colors::YELLOW)
            )
        };

        // Show warning indicator if there's an override but only 1 source
        let warning = if self.has_override && self.sources.len() == 1 {
            format!(
                " {}",
                format_icon_colored(NerdFont::Warning, colors::YELLOW)
            )
        } else {
            String::new()
        };

        format!(
            "{} {} ({} source{}){}{}",
            format_icon_colored(NerdFont::File, colors::SKY),
            self.display_path,
            self.sources.len(),
            if self.sources.len() == 1 { "" } else { "s" },
            warning,
            status
        )
    }

    fn fzf_key(&self) -> String {
        self.display_path.clone()
    }

    fn fzf_preview(&self) -> FzfPreview {
        let mut b = PreviewBuilder::new()
            .header(NerdFont::File, &self.display_path)
            .blank();

        if let Some(override_status) = &self.override_status {
            let status_color = if override_status.exists {
                colors::PEACH
            } else {
                colors::YELLOW
            };
            let label = if override_status.exists {
                "Override active"
            } else {
                "Override set but source missing"
            };
            b = b
                .line(
                    status_color,
                    Some(NerdFont::Star),
                    &format!(
                        "{}: {} / {}",
                        label, override_status.source.repo_name, override_status.source.subdir_name
                    ),
                )
                .blank();
        } else if let Some(default_source) = &self.default_source {
            b = b
                .line(
                    colors::GREEN,
                    Some(NerdFont::Check),
                    &format!(
                        "Default (no override): {} / {}",
                        default_source.repo_name, default_source.subdir_name
                    ),
                )
                .blank();
        } else {
            b = b
                .line(
                    colors::YELLOW,
                    Some(NerdFont::Warning),
                    "No active default source found",
                )
                .blank();
        }

        // Show warning if there's an override but only 1 source
        if self.has_override && self.sources.len() == 1 {
            b = b
                .line(
                    colors::YELLOW,
                    Some(NerdFont::Warning),
                    "Unnecessary override detected",
                )
                .blank()
                .text("This file has an override set, but only one source exists.")
                .text("The override is not needed - select to remove it.")
                .blank();
        }

        b = b.line(colors::MAUVE, Some(NerdFont::List), "Available sources:");

        for (i, source) in self.sources.iter().enumerate() {
            let status = if let Some(override_status) = &self.override_status {
                if override_status.source.repo_name == source.repo_name
                    && override_status.source.subdir_name == source.subdir_name
                {
                    " (override)"
                } else {
                    ""
                }
            } else if let Some(default_source) = &self.default_source {
                if default_source.repo_name == source.repo_name
                    && default_source.subdir_name == source.subdir_name
                {
                    " (default)"
                } else {
                    ""
                }
            } else {
                ""
            };
            b = b.indented_line(
                colors::TEXT,
                None,
                &format!(
                    "{}. {} / {}{}",
                    i + 1,
                    source.repo_name,
                    source.subdir_name,
                    status
                ),
            );
        }
        FzfPreview::Text(b.build_string())
    }
}

/// Menu item for browsing dotfiles (includes option to pick new file).
#[derive(Clone)]
pub enum BrowseMenuItem {
    /// An existing dotfile.
    Dotfile(Arc<DiscoveredDotfile>),
    /// Pick a new file to track.
    PickNewFile,
    /// Cancel.
    Cancel,
}

impl FzfSelectable for BrowseMenuItem {
    fn fzf_display_text(&self) -> String {
        match self {
            BrowseMenuItem::Dotfile(d) => d.fzf_display_text(),
            BrowseMenuItem::PickNewFile => format!(
                "{} Track new file...",
                format_icon_colored(NerdFont::Plus, colors::GREEN)
            ),
            BrowseMenuItem::Cancel => format!(
                "{} Cancel",
                format_icon_colored(NerdFont::Cross, colors::OVERLAY0)
            ),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            BrowseMenuItem::Dotfile(d) => d.fzf_key(),
            BrowseMenuItem::PickNewFile => "!__pick_new__".to_string(),
            BrowseMenuItem::Cancel => "!__cancel__".to_string(),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        match self {
            BrowseMenuItem::Dotfile(d) => d.fzf_preview(),
            BrowseMenuItem::PickNewFile => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::Plus, "Track New File")
                    .blank()
                    .text("Open file picker to select a file from your system.")
                    .blank()
                    .text("Use this to:")
                    .bullet("Add a new dotfile to a repository")
                    .bullet("Track a config file that isn't managed yet")
                    .bullet("Create an alternative for any file")
                    .build_string(),
            ),
            BrowseMenuItem::Cancel => FzfPreview::Text(
                PreviewBuilder::new()
                    .header(NerdFont::Cross, "Cancel")
                    .blank()
                    .text("Exit without making changes.")
                    .build_string(),
            ),
        }
    }
}
