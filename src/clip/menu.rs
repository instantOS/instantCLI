use std::time::Duration;

use anyhow::Result;

use crate::common::shell::current_exe_command;
use crate::menu_utils::{
    ChoiceFrame, FzfPreview, FzfSelectable, FzfWrapper, HeaderBuilder, MenuCursor, MenuKey,
    MenuKeybind,
};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored, hex_to_ansi_fg};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;
use crate::ui::{Level, emit};

use super::history::{self, ClipBackend, ClipEntry};
use super::service;

const RESET: &str = "\x1b[0m";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipMenuItem(pub ClipEntry);

impl FzfSelectable for ClipMenuItem {
    fn fzf_display_text(&self) -> String {
        let summary = friendly_summary(&self.0.summary);
        let color = hex_to_ansi_fg(colors::TEXT);
        format!(
            "{} {color}{summary}{RESET}",
            format_icon_colored(NerdFont::Clipboard, colors::BLUE)
        )
    }

    fn fzf_preview(&self) -> FzfPreview {
        FzfPreview::Command(format!("{} clip preview \"$1\"", current_exe_command()))
    }

    fn fzf_key(&self) -> String {
        self.0.id.clone()
    }
}

fn friendly_summary(summary: &str) -> String {
    let summary = summary.replace('\t', " ");
    let Some(details) = summary
        .strip_prefix("[[ binary data ")
        .and_then(|value| value.strip_suffix(" ]]"))
    else {
        return summary;
    };
    let parts: Vec<_> = details.split_whitespace().collect();
    let kind = parts
        .iter()
        .find(|part| is_image_format(part))
        .map_or("Binary", |_| "Image");
    let format = parts
        .iter()
        .find(|part| is_image_format(part))
        .map(|part| part.to_ascii_uppercase());
    let dimensions = parts
        .iter()
        .find(|part| {
            part.split_once('x').is_some_and(|(width, height)| {
                width.chars().all(|c| c.is_ascii_digit())
                    && height.chars().all(|c| c.is_ascii_digit())
            })
        })
        .map(|part| part.replace('x', "×"));
    let size = (parts.len() >= 2).then(|| format!("{} {}", parts[0], parts[1]));

    std::iter::once(kind.to_string())
        .chain(format)
        .chain(dimensions)
        .chain(size)
        .collect::<Vec<_>>()
        .join(" · ")
}

fn is_image_format(value: &&str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "svg"
    )
}

/// Build a static preview pane. Static previews never run the streaming
/// renderer, so they must clear leftover preview images from a previously
/// selected entry themselves.
fn static_preview(builder: PreviewBuilder) -> FzfPreview {
    let mut text = String::new();
    if super::preview::terminal_graphics_supported() {
        text.push_str(super::preview::CLEAR_GRAPHICS);
    }
    text.push_str(&builder.build_string());
    FzfPreview::Text(text)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ClipMainItem {
    Entry(ClipMenuItem),
    Capture {
        backend: ClipBackend,
        enabled: bool,
        legacy_active: bool,
    },
    Settings,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipKeybindAction {
    Edit,
    Delete,
    Settings,
    EnableCapture,
}

fn clip_keybinds(
    capture_active: bool,
    capture_enabled: bool,
) -> Result<Vec<MenuKeybind<ClipKeybindAction>>> {
    let mut keybinds = vec![
        MenuKeybind::new(
            MenuKey::new("ctrl-e")?,
            "edit in Neovim",
            ClipKeybindAction::Edit,
        ),
        MenuKeybind::new(MenuKey::new("ctrl-d")?, "delete", ClipKeybindAction::Delete),
        MenuKeybind::new(
            MenuKey::new("ctrl-o")?,
            "settings",
            ClipKeybindAction::Settings,
        ),
    ];
    if !capture_active {
        keybinds.push(MenuKeybind::new(
            MenuKey::new("alt-e")?,
            if capture_enabled {
                "start capture"
            } else {
                "enable capture"
            },
            ClipKeybindAction::EnableCapture,
        ));
    }
    Ok(keybinds)
}

impl FzfSelectable for ClipMainItem {
    fn fzf_display_text(&self) -> String {
        match self {
            Self::Entry(entry) => entry.fzf_display_text(),
            Self::Capture {
                enabled,
                legacy_active,
                ..
            } => format!(
                "{} {}",
                format_icon_colored(NerdFont::PlayCircle, colors::GREEN),
                if *legacy_active {
                    "Migrate clipboard capture"
                } else if *enabled {
                    "Start clipboard capture"
                } else {
                    "Enable clipboard capture"
                }
            ),
            Self::Settings => format!(
                "{} Settings",
                format_icon_colored(NerdFont::Gear, colors::MAUVE)
            ),
            Self::Close => format!("{} Close", format_back_icon()),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        match self {
            Self::Entry(entry) => entry.fzf_preview(),
            Self::Capture {
                backend,
                enabled,
                legacy_active,
            } => {
                let mut builder = PreviewBuilder::new()
                    .header(
                        NerdFont::PlayCircle,
                        if *legacy_active {
                            "Migrate Clipboard Capture"
                        } else if *enabled {
                            "Start Clipboard Capture"
                        } else {
                            "Enable Clipboard Capture"
                        },
                    )
                    .field("Backend", backend.name());
                if *legacy_active {
                    builder = builder
                        .text("An older capture service is still running.")
                        .blank()
                        .text("Select to migrate it to the current service.");
                } else if *enabled {
                    builder = builder
                        .text("Capture is enabled for future logins but is not running")
                        .text("in this session.")
                        .blank()
                        .text("Starting it retries after a skipped start or a start limit.");
                } else {
                    builder = builder
                        .text("Start clipboard capture now and automatically on future")
                        .text("graphical logins.");
                }
                static_preview(
                    builder
                        .blank()
                        .text("Existing clipboard history is preserved."),
                )
            }
            Self::Settings => static_preview(
                PreviewBuilder::new()
                    .header(NerdFont::Gear, "Clipboard Settings")
                    .text("Manage background capture and clear clipboard history."),
            ),
            Self::Close => static_preview(
                PreviewBuilder::new()
                    .header(NerdFont::Cross, "Close")
                    .text("Exit without changing the clipboard."),
            ),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            // The dynamic preview command receives this key as its entry ID.
            Self::Entry(entry) => entry.fzf_key(),
            Self::Capture { .. } => "__capture__".to_string(),
            Self::Settings => "__settings__".to_string(),
            Self::Close => "__close__".to_string(),
        }
    }
}

fn history_items(actions: &[ClipMainItem], entries: Vec<ClipEntry>) -> Vec<ClipMainItem> {
    actions
        .iter()
        .cloned()
        .chain(
            entries
                .into_iter()
                .map(|entry| ClipMainItem::Entry(ClipMenuItem(entry))),
        )
        .collect()
}

fn history_frame(items: Vec<ClipMainItem>, action_count: usize) -> ChoiceFrame<ClipMainItem> {
    let count = items.len() - action_count;
    let noun = if count == 1 { "entry" } else { "entries" };
    let icon = format_icon_colored(NerdFont::Database, colors::BLUE);
    ChoiceFrame::from_items(items).with_status(format!("{icon} {count} {noun}"))
}

pub fn run(backend: ClipBackend) -> Result<()> {
    let mut cursor = MenuCursor::new();
    loop {
        let status = service::status(backend);
        let entries = if status.installed {
            history::load()?
        } else {
            Vec::new()
        };
        let mut actions = vec![ClipMainItem::Close, ClipMainItem::Settings];
        if !status.active {
            actions.push(ClipMainItem::Capture {
                backend,
                enabled: status.enabled,
                legacy_active: status.legacy_active,
            });
        }
        let items = history_items(&actions, entries);

        let initial_index = cursor.initial_index(&items).or_else(|| {
            items
                .iter()
                .position(|item| matches!(item, ClipMainItem::Entry(_)))
                .or_else(|| {
                    items
                        .iter()
                        .position(|item| matches!(item, ClipMainItem::Capture { .. }))
                })
                .or_else(|| {
                    items
                        .iter()
                        .position(|item| matches!(item, ClipMainItem::Settings))
                })
        });
        let capture_label = if status.active {
            "capturing"
        } else {
            "stopped"
        };
        let capture_color = if status.active {
            colors::GREEN
        } else {
            colors::YELLOW
        };
        let header = HeaderBuilder::new(NerdFont::Clipboard, "Clipboard History")
            .status(NerdFont::Circle, capture_label, capture_color)
            .build();

        let keybinds = clip_keybinds(status.active, status.enabled)?;

        let (choice, updates) = FzfWrapper::menu()
            .cursor(initial_index)
            .header(header)
            .live_items(history_frame(items.clone(), actions.len()))?;
        let choice = choice.keybinds(&keybinds);
        let selection = if status.installed {
            updates.refresh_while(
                Duration::from_millis(500),
                |dismissed| {
                    Ok(history::load_while_open(dismissed)?.map(|entries| {
                        history_frame(history_items(&actions, entries), actions.len())
                    }))
                },
                || choice.select(),
            )?
        } else {
            drop(updates);
            choice.select()?
        };
        let crate::menu_utils::DialogOutcome::Submitted(selection) = selection else {
            return Ok(());
        };
        let selected_item = selection.items.into_iter().next();
        if let Some(item) = &selected_item {
            cursor.update(item, &items);
        }

        match (selection.action, selected_item) {
            (Some(ClipKeybindAction::Edit), Some(ClipMainItem::Entry(entry))) => {
                if let Err(error) = super::edit::run(&entry.0) {
                    FzfWrapper::message(&format!("Could not edit clipboard entry: {error:#}"))?;
                }
            }
            (Some(ClipKeybindAction::Delete), Some(ClipMainItem::Entry(entry))) => {
                history::delete(&entry.0)?;
                emit(
                    Level::Success,
                    "clip.deleted",
                    &format!("Deleted clipboard entry {}.", entry.0.id),
                    Some(serde_json::json!({ "id": entry.0.id })),
                );
            }
            (Some(ClipKeybindAction::Settings), _) => super::settings::run(backend)?,
            (Some(ClipKeybindAction::EnableCapture), _) => {
                service::enable(backend)?;
            }
            (Some(ClipKeybindAction::Delete | ClipKeybindAction::Edit), _) | (None, None) => {}
            (None, Some(selection)) => match selection {
                ClipMainItem::Entry(entry) => {
                    return history::restore(&entry.0);
                }
                ClipMainItem::Capture { backend, .. } => {
                    service::enable(backend)?;
                }
                ClipMainItem::Settings => super::settings::run(backend)?,
                ClipMainItem::Close => return Ok(()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> ClipEntry {
        ClipEntry {
            id: "abc123".into(),
            summary: "hello world".into(),
            source: super::super::history::EntrySource::Memory(b"hello\nworld\n".to_vec()),
        }
    }

    #[test]
    fn menu_item_has_stable_key_and_full_preview() {
        let item = ClipMenuItem(entry());
        assert_eq!(item.fzf_key(), "abc123");
        assert!(item.fzf_display_text().contains("hello world"));
        let FzfPreview::Command(preview) = item.fzf_preview() else {
            panic!("expected command preview");
        };
        assert!(preview.contains("clip preview"));
    }

    #[test]
    fn main_menu_preserves_entry_id_for_dynamic_preview() {
        let item = ClipMainItem::Entry(ClipMenuItem(entry()));
        assert_eq!(item.fzf_key(), "abc123");
    }

    #[test]
    fn binary_summaries_are_human_readable() {
        assert_eq!(
            friendly_summary("[[ binary data 2 KiB png ]]"),
            "Image · PNG · 2 KiB"
        );
        assert_eq!(
            friendly_summary("[[ binary data 76 KiB png 1249x364 ]]"),
            "Image · PNG · 1249×364 · 76 KiB"
        );
    }

    #[test]
    fn capture_keybind_only_appears_while_capture_is_stopped() {
        let stopped = clip_keybinds(false, false).unwrap();
        let restart = clip_keybinds(false, true).unwrap();
        let active = clip_keybinds(true, true).unwrap();

        assert!(
            stopped
                .iter()
                .any(|bind| bind.keyboard_key().map(|key| key.as_str()) == Some("alt-e"))
        );
        assert!(
            restart
                .iter()
                .any(|bind| bind.keyboard_key().map(|key| key.as_str()) == Some("alt-e"))
        );
        assert!(
            !active
                .iter()
                .any(|bind| bind.keyboard_key().map(|key| key.as_str()) == Some("alt-e"))
        );
        for binds in [&stopped, &active] {
            assert!(
                binds
                    .iter()
                    .any(
                        |bind| bind.keyboard_key().map(|key| key.as_str()) == Some("ctrl-e")
                            && bind.action == ClipKeybindAction::Edit
                    )
            );
        }
        assert!(
            active
                .iter()
                .any(|bind| bind.keyboard_key().map(|key| key.as_str()) == Some("ctrl-d"))
        );
        assert!(
            active
                .iter()
                .any(|bind| bind.keyboard_key().map(|key| key.as_str()) == Some("ctrl-o"))
        );
    }
}
