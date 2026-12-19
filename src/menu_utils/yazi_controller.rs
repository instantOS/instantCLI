//! Controller navigation for Yazi through Yazi's DDS remote-control CLI.
//!
//! Yazi only understands terminal keyboard/mouse events, so controller input
//! is translated into Yazi actions with `ya emit-to <client-id> <action>`.
//! The listener and the explicit client ID exist only while a controller is
//! present and the Yazi process is running.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Result, anyhow};
use wait_timeout::ChildExt;

use crate::menu_utils::gamepad::{self, Control, GamepadButton, LabelLayout, Reader};

const ACTION_TIMEOUT: Duration = Duration::from_millis(500);

pub(crate) struct YaziController {
    client_id: u64,
    ya_path: PathBuf,
    hint: String,
}

impl YaziController {
    /// Prepare controller support for a Yazi launch. Returns `Ok(None)` when
    /// no controller is connected so keyboard-only launches are unchanged and
    /// pay no listener or helper lookup cost.
    pub(crate) fn prepare(yazi_path: &Path, multi: bool) -> Result<Option<Self>> {
        let Some(layout) = gamepad::label_layout() else {
            return Ok(None);
        };
        let ya_path = resolve_ya(yazi_path).ok_or_else(|| {
            anyhow!(
                "Controller navigation in Yazi requires the `ya` CLI matching `yazi`.\n\
                 Install the Yazi CLI package (for example `yazi-cli` on Alpine) so `ya` is available."
            )
        })?;

        Ok(Some(Self {
            client_id: unique_client_id(),
            ya_path,
            hint: controller_hint(layout, multi),
        }))
    }

    pub(crate) fn add_client_id(&self, cmd: &mut Command) {
        cmd.arg("--client-id").arg(self.client_id.to_string());
    }

    pub(crate) fn picker_hint(&self) -> &str {
        &self.hint
    }

    /// Start forwarding controller events to the running Yazi instance. Keep
    /// the returned reader alive until Yazi exits so the worker is joined and
    /// the evdev devices are released.
    pub(crate) fn attach(&self) -> Option<Reader> {
        let ya_path = self.ya_path.clone();
        let client_id = self.client_id;
        Reader::start(move |control| {
            let Some(args) = yazi_action(control) else {
                return false;
            };
            emit_action(&ya_path, client_id, args)
        })
    }
}

fn resolve_ya(yazi_path: &Path) -> Option<PathBuf> {
    let sibling_name = if cfg!(windows) { "ya.exe" } else { "ya" };
    let mut candidates = Vec::new();
    if let Some(parent) = yazi_path.parent() {
        candidates.push(parent.join(sibling_name));
    }
    if let Ok(canonical) = yazi_path.canonicalize()
        && let Some(parent) = canonical.parent()
    {
        candidates.push(parent.join(sibling_name));
    }
    for candidate in candidates {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    which::which("ya").ok()
}

fn unique_client_id() -> u64 {
    let id = rand::random::<u64>();
    if id == 0 { 1 } else { id }
}

fn controller_hint(layout: LabelLayout, multi: bool) -> String {
    let mut parts = vec![
        "D-pad: move".to_string(),
        "Right: enter".to_string(),
        "Left: parent".to_string(),
    ];
    if multi {
        parts.push(format!("{}: mark", layout.label(GamepadButton::West)));
    }
    parts.push(format!("{}: choose", layout.confirm_label()));
    parts.push(format!("{}: cancel", layout.back_label()));
    parts.join(" • ")
}

/// Map a controller input to a Yazi action and its arguments.
fn yazi_action(control: Control) -> Option<&'static [&'static str]> {
    Some(match control {
        Control::Up => &["arrow", "prev"],
        Control::Down => &["arrow", "next"],
        Control::Left => &["leave"],
        Control::Right => &["enter"],
        Control::Confirm => &["open"],
        Control::Back => &["quit"],
        Control::Shortcut(GamepadButton::West) => &["toggle"],
        Control::Shortcut(GamepadButton::LeftShoulder) => &["arrow", "-100%"],
        Control::Shortcut(GamepadButton::RightShoulder) => &["arrow", "100%"],
        Control::Shortcut(GamepadButton::North) => return None,
    })
}

fn emit_action(ya_path: &Path, client_id: u64, action: &[&str]) -> bool {
    let mut child = match Command::new(ya_path)
        .arg("emit-to")
        .arg(client_id.to_string())
        .args(action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            if crate::ui::is_debug_enabled() {
                eprintln!("Failed to launch Yazi controller helper: {error}");
            }
            return false;
        }
    };

    match child.wait_timeout(ACTION_TIMEOUT) {
        Ok(Some(status)) if status.success() => true,
        Ok(Some(status)) => {
            if crate::ui::is_debug_enabled() {
                eprintln!("Yazi controller action failed with status {status}");
            }
            false
        }
        Ok(None) => {
            let _ = child.kill();
            let _ = child.wait();
            if crate::ui::is_debug_enabled() {
                eprintln!("Yazi controller action timed out");
            }
            false
        }
        Err(error) => {
            if crate::ui::is_debug_enabled() {
                eprintln!("Failed to wait for Yazi controller helper: {error}");
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_actions_cover_navigation_selection_and_cancel() {
        assert_eq!(yazi_action(Control::Up), Some(&["arrow", "prev"][..]));
        assert_eq!(yazi_action(Control::Down), Some(&["arrow", "next"][..]));
        assert_eq!(yazi_action(Control::Left), Some(&["leave"][..]));
        assert_eq!(yazi_action(Control::Right), Some(&["enter"][..]));
        assert_eq!(yazi_action(Control::Confirm), Some(&["open"][..]));
        assert_eq!(yazi_action(Control::Back), Some(&["quit"][..]));
        assert_eq!(
            yazi_action(Control::Shortcut(GamepadButton::West)),
            Some(&["toggle"][..])
        );
        assert_eq!(yazi_action(Control::Shortcut(GamepadButton::North)), None);
        assert_eq!(
            yazi_action(Control::Shortcut(GamepadButton::RightShoulder)),
            Some(&["arrow", "100%"][..])
        );
    }

    #[test]
    fn hint_mentions_multi_marking_only_for_multi_pickers() {
        let single = controller_hint(LabelLayout::Xbox, false);
        assert!(single.contains("A: choose"));
        assert!(single.contains("B: cancel"));
        assert!(!single.contains("mark"));

        let multi = controller_hint(LabelLayout::PlayStation, true);
        assert!(multi.contains("Square: mark"));
        assert!(multi.contains("Cross: choose"));
        assert!(multi.contains("Circle: cancel"));
    }

    #[test]
    #[cfg(unix)]
    fn resolve_ya_prefers_the_binary_next_to_yazi() {
        let dir = tempfile::tempdir().unwrap();
        let yazi = dir.path().join("yazi");
        let ya = dir.path().join("ya");
        std::fs::write(&yazi, b"").unwrap();
        std::fs::write(&ya, b"").unwrap();
        assert_eq!(resolve_ya(&yazi), Some(ya));
    }

    #[test]
    #[cfg(unix)]
    fn emit_action_invokes_the_dds_cli_with_the_client_id() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join("record");
        let ya = dir.path().join("ya");
        std::fs::write(
            &ya,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
                record.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ya, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(emit_action(&ya, 42, &["arrow", "next"]));
        assert_eq!(
            std::fs::read_to_string(record).unwrap(),
            "emit-to\n42\narrow\nnext\n"
        );
    }
}
