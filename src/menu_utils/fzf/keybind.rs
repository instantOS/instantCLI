//! Validation, fzf configuration, and presentation for menu keybinds.

use std::collections::HashSet;
use std::process::Command;

use anyhow::{Result, anyhow, bail};

use super::types::{MenuHint, MenuKeybind};
use crate::ui::catppuccin::{colors, hex_to_ansi_bg, hex_to_ansi_fg};
use crate::ui::nerd_font::NerdFont;
use crate::ui::text::{display_width, truncate_to_width};

const ANSI_RESET: &str = "\x1b[0m";
const HINT_MAX_WIDTH: usize = 96;
const HINT_MIN_WIDTH: usize = 12;
// The estimated pane width includes fzf's horizontal padding, gutter and borders.
const HINT_CHROME_WIDTH: usize = 8;
const SEPARATOR_WIDTH: usize = 5;

struct HintSegment {
    styled: String,
    width: usize,
}

pub(super) fn validate<A>(keybinds: &[MenuKeybind<A>]) -> Result<()> {
    let mut keys = HashSet::new();
    let mut buttons = HashSet::new();
    for bind in keybinds {
        if let Some(key) = bind.keyboard_key()
            && !keys.insert(key.as_str())
        {
            bail!("duplicate menu keybind: {key}");
        }
        if let Some(button) = bind.gamepad
            && !buttons.insert(button)
        {
            bail!("duplicate menu gamepad shortcut: {button:?}");
        }
    }
    Ok(())
}

pub(super) fn action_token(index: usize) -> String {
    format!("action-{index}")
}

pub(super) fn compact_action(index: usize) -> String {
    format!("print({})+accept", action_token(index))
}

pub(super) fn configure_command<A>(command: &mut Command, keybinds: &[MenuKeybind<A>]) {
    for (index, bind) in keybinds.iter().enumerate() {
        if let Some(key) = bind.keyboard_key() {
            command
                .arg("--bind")
                .arg(format!("{key}:{}", compact_action(index)));
        }
    }
}

/// Resolve the renderer's action token independently of the input that invoked it.
pub(super) fn resolve_action<A: Clone>(token: &str, keybinds: &[MenuKeybind<A>]) -> Result<A> {
    token
        .strip_prefix("action-")
        .and_then(|index| index.parse::<usize>().ok())
        .filter(|&index| action_token(index) == token)
        .and_then(|index| keybinds.get(index))
        .map(|bind| bind.action.clone())
        .ok_or_else(|| anyhow!("fzf returned unknown keybind token {token:?}"))
}

fn normalize_label(label: &str) -> String {
    label
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_segment(bind: &MenuHint, max_width: usize) -> HintSegment {
    let key = truncate_to_width(&normalize_label(&bind.key), max_width.saturating_sub(2));
    let key_width = display_width(&key) + 2;
    let label = normalize_label(&bind.label);
    let label_gap = usize::from(!label.is_empty()) * 2;
    let label = truncate_to_width(&label, max_width.saturating_sub(key_width + label_gap));

    let keycap = format!(
        "{}{}\x1b[1m {key} {ANSI_RESET}",
        hex_to_ansi_bg(colors::SURFACE0),
        hex_to_ansi_fg(colors::MAUVE),
    );
    let styled = if label.is_empty() {
        keycap
    } else {
        format!(
            "{keycap}  {}{label}{ANSI_RESET}",
            hex_to_ansi_fg(colors::SUBTEXT0)
        )
    };

    HintSegment {
        styled,
        width: key_width + usize::from(!label.is_empty()) * 2 + display_width(&label),
    }
}

fn hint_width(responsive_layout: bool) -> usize {
    let list_width = if responsive_layout {
        super::utils::get_responsive_layout().list_width
    } else {
        super::utils::get_terminal_dimensions()
            .map(|(columns, _)| usize::from(columns).saturating_sub(4))
            .unwrap_or(76)
    };
    list_width
        .saturating_sub(HINT_CHROME_WIDTH)
        .clamp(HINT_MIN_WIDTH, HINT_MAX_WIDTH)
}

/// Render accent keycaps and muted labels, wrapping complete bindings to the
/// estimated width of the fzf list pane.
pub(super) fn render_hint<A>(
    keybinds: &[MenuKeybind<A>],
    hints: &[MenuHint],
    responsive_layout: bool,
) -> String {
    let layout = if keybinds.iter().any(|bind| bind.gamepad.is_some()) {
        super::gamepad::label_layout()
    } else {
        None
    };
    render_hint_at_width_with_gamepad(keybinds, hints, hint_width(responsive_layout), layout)
}

#[cfg(test)]
fn render_hint_at_width<A>(
    keybinds: &[MenuKeybind<A>],
    hints: &[MenuHint],
    max_width: usize,
) -> String {
    render_hint_at_width_with_gamepad(keybinds, hints, max_width, None)
}

fn render_hint_at_width_with_gamepad<A>(
    keybinds: &[MenuKeybind<A>],
    hints: &[MenuHint],
    max_width: usize,
    layout: Option<super::gamepad::LabelLayout>,
) -> String {
    let icon = match layout {
        Some(_) => NerdFont::Gamepad,
        None => NerdFont::Keyboard,
    };
    let icon = char::from(icon);
    let prefix_width = display_width(&icon.to_string()) + 2;
    let first_prefix = format!("{}{icon}{ANSI_RESET}  ", hex_to_ansi_fg(colors::BLUE));
    let continuation_prefix = " ".repeat(prefix_width);
    let separator = format!("{}  •  {ANSI_RESET}", hex_to_ansi_fg(colors::SURFACE2));
    let content_width = max_width
        .saturating_sub(prefix_width)
        .max(HINT_MIN_WIDTH.saturating_sub(prefix_width));

    let mut lines = vec![first_prefix];
    let mut line_width = prefix_width;
    let mut has_segment = false;
    let mut seen = HashSet::new();
    let all_hints = keybinds
        .iter()
        .flat_map(|bind| {
            let key = bind.keyboard_key().map(|key| key.display_name());
            let button = bind
                .gamepad
                .zip(layout)
                .map(|(button, layout)| layout.label(button));
            let hints = match (key, button) {
                (Some(key), Some(button)) => {
                    let combined = format!("{key} / {button}");
                    // Preserve the label on narrow panes by wrapping the two
                    // controls as separate hints when the full segment won't fit.
                    if display_width(&combined) + 4 + display_width(&normalize_label(&bind.label))
                        <= content_width
                    {
                        [Some(MenuHint::new(combined, &bind.label)), None]
                    } else {
                        [
                            Some(MenuHint::new(key, &bind.label)),
                            Some(MenuHint::new(button, &bind.label)),
                        ]
                    }
                }
                (Some(key), None) => [Some(MenuHint::new(key, &bind.label)), None],
                (None, Some(button)) => [Some(MenuHint::new(button, &bind.label)), None],
                (None, None) => [None, None],
            };
            hints.into_iter().flatten()
        })
        .chain(hints.iter().cloned())
        .filter(|hint| seen.insert(normalize_label(&hint.key)));
    for segment in all_hints.map(|hint| render_segment(&hint, content_width)) {
        let separator_width = if has_segment { SEPARATOR_WIDTH } else { 0 };
        if has_segment && line_width + separator_width + segment.width > max_width {
            lines.push(continuation_prefix.clone());
            line_width = prefix_width;
            has_segment = false;
        }
        if has_segment {
            lines.last_mut().expect("line exists").push_str(&separator);
            line_width += SEPARATOR_WIDTH;
        }
        lines
            .last_mut()
            .expect("line exists")
            .push_str(&segment.styled);
        line_width += segment.width;
        has_segment = true;
    }

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_utils::{MenuKey, default_fzf_key};

    #[test]
    fn hints_use_keycaps_sanitize_labels_and_wrap_whole_bindings() {
        let binds = [
            MenuKeybind::new(MenuKey::new("ctrl-e").unwrap(), "edit\n  entry", 1u8),
            MenuKeybind::new(MenuKey::new("alt-d").unwrap(), "delete", 2u8),
        ];
        let rendered = render_hint_at_width(&binds, &[], 30);
        let plain = default_fzf_key(&rendered);
        let lines = plain.lines().collect::<Vec<_>>();

        assert_eq!(lines.len(), 2);
        assert!(plain.contains(char::from(NerdFont::Keyboard)));
        assert!(plain.contains("Ctrl E   edit entry"));
        assert!(plain.contains("Alt D   delete"));
        assert!(lines.iter().all(|line| display_width(line) <= 30));
        assert!(rendered.contains(&hex_to_ansi_bg(colors::SURFACE0)));
    }

    #[test]
    fn hints_separate_bindings_when_they_fit() {
        let binds = [
            MenuKeybind::new(MenuKey::new("ctrl-e").unwrap(), "edit", 1u8),
            MenuKeybind::new(MenuKey::new("alt-d").unwrap(), "delete", 2u8),
        ];
        let plain = default_fzf_key(&render_hint_at_width(&binds, &[], 80));

        assert_eq!(plain.lines().count(), 1);
        assert!(plain.contains("edit  •   Alt D"));
    }

    #[test]
    fn overlong_labels_are_truncated_to_the_hint_width() {
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit an exceptionally long entry label",
            1u8,
        )];
        let plain = default_fzf_key(&render_hint_at_width(&binds, &[], 24));

        assert!(plain.contains('…'));
        assert!(plain.lines().all(|line| display_width(line) <= 24));
    }

    #[test]
    fn native_and_typed_hints_share_styles_and_are_not_repeated() {
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-d").unwrap(),
            "default",
            (),
        )];
        let hints = [
            MenuHint::new("Ctrl D", "duplicate"),
            MenuHint::new("Enter", "open"),
        ];
        let rendered = render_hint_at_width(&binds, &hints, 90);
        let plain = default_fzf_key(&rendered);
        assert_eq!(plain.matches("Ctrl D").count(), 1);
        assert!(!plain.contains("duplicate"));
        assert!(plain.contains("Enter   open"));
        assert_eq!(
            rendered.matches(&hex_to_ansi_bg(colors::SURFACE0)).count(),
            2
        );
    }

    #[test]
    fn gamepad_hints_are_hidden_when_no_controller_is_detected() -> Result<()> {
        use crate::menu_utils::GamepadButton;

        let sort =
            MenuKeybind::new(MenuKey::new("ctrl-s")?, "Sort", 1).with_gamepad(GamepadButton::West);
        let details = MenuKeybind::gamepad(GamepadButton::North, "Details", 2);
        let binds = [sort, details];
        let rendered = default_fzf_key(&render_hint_at_width_with_gamepad(&binds, &[], 90, None));
        assert!(rendered.contains(char::from(NerdFont::Keyboard)));
        assert!(!rendered.contains(char::from(NerdFont::Gamepad)));
        assert!(rendered.contains("Ctrl S   Sort"));
        assert!(!rendered.contains("Details"));
        assert!(!rendered.contains("Square"));
        Ok(())
    }

    #[test]
    fn gamepad_hints_share_the_action_label_and_duplicate_buttons_are_rejected() -> Result<()> {
        use super::super::gamepad::LabelLayout;
        use crate::menu_utils::GamepadButton;

        let sort =
            MenuKeybind::new(MenuKey::new("ctrl-s")?, "Sort", 1).with_gamepad(GamepadButton::West);
        let details = MenuKeybind::gamepad(GamepadButton::North, "Details", 2);
        let binds = [sort.clone(), details];
        let rendered =
            render_hint_at_width_with_gamepad(&binds, &[], 90, Some(LabelLayout::PlayStation));
        let plain = default_fzf_key(&rendered);
        assert!(plain.contains("Ctrl S / Square   Sort"));
        assert!(plain.contains("Triangle   Details"));
        let narrow =
            render_hint_at_width_with_gamepad(&binds[..1], &[], 23, Some(LabelLayout::Generic));
        let narrow = default_fzf_key(&narrow);
        assert!(narrow.contains("Ctrl S   Sort"));
        assert!(narrow.contains("X / Square   Sort"));
        assert_eq!(resolve_action("action-1", &binds)?, 2);
        assert!(validate(&[sort, MenuKeybind::gamepad(GamepadButton::West, "other", 3)]).is_err());
        Ok(())
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        let binds = [
            MenuKeybind::new(MenuKey::new("ctrl-e").unwrap(), "a", 1u8),
            MenuKeybind::new(MenuKey::new("ctrl-e").unwrap(), "b", 2u8),
        ];

        assert_eq!(
            validate(&binds).unwrap_err().to_string(),
            "duplicate menu keybind: ctrl-e"
        );
    }
}
