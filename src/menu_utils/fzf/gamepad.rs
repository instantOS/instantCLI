//! fzf adapter for the shared evdev gamepad listener.

#[cfg(target_os = "linux")]
use std::io::{BufRead, BufReader, Write};
#[cfg(target_os = "linux")]
use std::os::unix::net::UnixStream;
use std::process::{Command, Output};

use anyhow::Result;

use super::types::MenuKeybind;
#[cfg(target_os = "linux")]
use crate::menu_utils::GamepadButton;
use crate::menu_utils::gamepad;
pub(super) use crate::menu_utils::gamepad::LabelLayout;
#[cfg(target_os = "linux")]
use crate::menu_utils::gamepad::{Control, ControllerState};

pub(super) fn label_layout() -> Option<LabelLayout> {
    gamepad::label_layout()
}

#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
const SOCKET_TIMEOUT: Duration = Duration::from_millis(100);

#[cfg(target_os = "linux")]
fn socket_directory() -> std::io::Result<tempfile::TempDir> {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let mut builder = tempfile::Builder::new();
    builder
        .prefix("ins-fzf-")
        .permissions(Permissions::from_mode(0o700));
    let dir = builder.tempdir()?;
    // Linux sockaddr_un has room for 108 bytes, including the terminating NUL.
    if dir
        .path()
        .join("input.sock")
        .as_os_str()
        .as_encoded_bytes()
        .len()
        >= 108
    {
        builder.tempdir_in("/tmp")
    } else {
        Ok(dir)
    }
}

#[cfg(target_os = "linux")]
fn fzf_action(control: Control, bindings: &[(GamepadButton, String)]) -> Option<&str> {
    match control {
        Control::Up => Some("trigger(up)"),
        Control::Down => Some("trigger(down)"),
        Control::Confirm => Some("trigger(enter)"),
        Control::Back => Some("trigger(esc)"),
        Control::Left | Control::Right => None,
        Control::Shortcut(button) => bindings
            .iter()
            .find_map(|(candidate, action)| (*candidate == button).then_some(action.as_str())),
    }
}

#[cfg(target_os = "linux")]
fn listen_with_presence<A>(
    socket: &Path,
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
    controller_present: bool,
) -> Option<gamepad::Reader> {
    let bindings: Vec<_> = keybinds
        .iter()
        .enumerate()
        .filter_map(|(index, bind)| Some((bind.gamepad?, action(index))))
        .collect();
    if !controller_present || !(navigation || !bindings.is_empty()) {
        return None;
    }

    let socket = socket.to_path_buf();
    gamepad::Reader::start(move |control| {
        let Some(action) = fzf_action(control, &bindings) else {
            return false;
        };
        post_action(&socket, action).is_ok()
    })
}

#[cfg(target_os = "linux")]
fn actively_absent() -> bool {
    matches!(gamepad::controller_state(), ControllerState::Absent)
}

/// Start the listener only when the menu opted into controller navigation
/// and a recent scan has not established that no controller is connected.
/// An unknown state starts the listener, which performs its first scan on its
/// worker thread rather than blocking menu setup.
#[cfg(target_os = "linux")]
pub(super) fn listen<A>(
    socket: &Path,
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
) -> Option<gamepad::Reader> {
    if (!navigation && !keybinds.iter().any(|bind| bind.gamepad.is_some())) || actively_absent() {
        return None;
    }
    listen_with_presence(socket, navigation, keybinds, action, true)
}

#[cfg(target_os = "linux")]
fn run_with_presence<A>(
    mut cmd: Command,
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
    controller_present: bool,
    mut run: impl FnMut(&mut Command) -> Result<Output>,
) -> Result<Output> {
    let wants_controller = navigation || keybinds.iter().any(|bind| bind.gamepad.is_some());
    if wants_controller && controller_present {
        match socket_directory() {
            Ok(dir) => {
                let socket = dir.path().join("input.sock");
                // fzf's socket is private to this process' temporary directory.
                cmd.arg("--listen").arg(&socket).env_remove("FZF_API_KEY");
                return {
                    let _reader = listen_with_presence(&socket, navigation, keybinds, action, true);
                    run(&mut cmd)
                };
            }
            Err(error) if crate::ui::is_debug_enabled() => {
                eprintln!("Gamepad input unavailable: {error}");
            }
            Err(_) => {}
        }
    }

    run(&mut cmd)
}

pub(super) fn run<A>(
    cmd: Command,
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
    run: impl FnMut(&mut Command) -> Result<Output>,
) -> Result<Output> {
    #[cfg(target_os = "linux")]
    {
        let wants_controller = navigation || keybinds.iter().any(|bind| bind.gamepad.is_some());
        run_with_presence(
            cmd,
            navigation,
            keybinds,
            action,
            wants_controller && !actively_absent(),
            run,
        )
    }

    #[cfg(not(target_os = "linux"))]
    {
        let mut cmd = cmd;
        let mut run = run;
        let _ = (navigation, keybinds, action);
        run(&mut cmd)
    }
}

#[cfg(target_os = "linux")]
fn post_action(socket: &Path, action: &str) -> std::io::Result<()> {
    let mut conn = UnixStream::connect(socket)?;
    conn.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    conn.set_write_timeout(Some(SOCKET_TIMEOUT))?;
    write!(
        conn,
        "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{action}",
        action.len()
    )?;
    let mut status = String::new();
    BufReader::new(conn).read_line(&mut status)?;
    if status.starts_with("HTTP/1.1 200 ") {
        Ok(())
    } else {
        Err(std::io::Error::other(
            "fzf did not accept the gamepad action",
        ))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    #[test]
    fn socket_requires_navigation_or_a_gamepad_shortcut_and_is_removed_on_exit() -> Result<()> {
        let key = super::super::types::MenuKey::new("ctrl-s")?;
        let keyboard = MenuKeybind::new(key, "sort", ());
        for (navigation, binds, controller, expected) in [
            (false, vec![keyboard.clone()], true, false),
            (true, vec![], true, true),
            (
                false,
                vec![MenuKeybind::gamepad(GamepadButton::West, "sort", ())],
                true,
                true,
            ),
            (true, vec![], false, false),
        ] {
            let mut socket_dir = None;
            let output = run_with_presence(
                Command::new("true"),
                navigation,
                &binds,
                super::super::keybind::compact_action,
                controller,
                |cmd| {
                    let args: Vec<_> = cmd.get_args().collect();
                    if let Some(position) = args.iter().position(|arg| *arg == "--listen") {
                        let socket = PathBuf::from(args[position + 1]);
                        let dir = socket
                            .parent()
                            .expect("socket lives in a temporary directory");
                        assert_eq!(dir.metadata()?.permissions().mode() & 0o077, 0);
                        socket_dir = Some(dir.to_owned());
                    }
                    Ok(cmd.output()?)
                },
            )?;
            assert!(output.status.success());
            assert_eq!(socket_dir.is_some(), expected);
            assert!(socket_dir.is_none_or(|dir| !dir.exists()));
        }
        Ok(())
    }

    #[test]
    fn fzf_action_maps_navigation_and_ignores_horizontal_dpad() {
        let bindings = vec![(GamepadButton::West, "sort".to_string())];
        assert_eq!(fzf_action(Control::Up, &bindings), Some("trigger(up)"));
        assert_eq!(fzf_action(Control::Down, &bindings), Some("trigger(down)"));
        assert_eq!(
            fzf_action(Control::Confirm, &bindings),
            Some("trigger(enter)")
        );
        assert_eq!(fzf_action(Control::Back, &bindings), Some("trigger(esc)"));
        assert_eq!(fzf_action(Control::Left, &bindings), None);
        assert_eq!(fzf_action(Control::Right, &bindings), None);
        assert_eq!(
            fzf_action(Control::Shortcut(GamepadButton::West), &bindings),
            Some("sort")
        );
        assert_eq!(
            fzf_action(Control::Shortcut(GamepadButton::North), &bindings),
            None
        );
    }
}
