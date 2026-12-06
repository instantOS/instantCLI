#[cfg(target_os = "linux")]
use std::path::Path;
use std::process::{Command, Output};

use anyhow::Result;

use super::types::{GamepadButton, MenuKeybind};

#[cfg(target_os = "linux")]
mod linux;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LabelLayout {
    Xbox,
    PlayStation,
    Generic,
}

impl LabelLayout {
    pub(super) fn label(self, button: GamepadButton) -> &'static str {
        use GamepadButton::*;
        match (self, button) {
            (Self::Xbox, West) => "X",
            (Self::Xbox, North) => "Y",
            (Self::Xbox, LeftShoulder) => "LB",
            (Self::Xbox, RightShoulder) => "RB",
            (Self::PlayStation, West) => "Square",
            (Self::PlayStation, North) => "Triangle",
            (Self::PlayStation, LeftShoulder) => "L1",
            (Self::PlayStation, RightShoulder) => "R1",
            (Self::Generic, West) => "X / Square",
            (Self::Generic, North) => "Y / Triangle",
            (Self::Generic, LeftShoulder) => "LB / L1",
            (Self::Generic, RightShoulder) => "RB / R1",
        }
    }
}

pub(super) fn label_layout() -> LabelLayout {
    #[cfg(target_os = "linux")]
    return linux::label_layout();

    #[cfg(not(target_os = "linux"))]
    LabelLayout::Generic
}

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
pub(super) fn listen<A>(
    socket: &Path,
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
) -> Option<linux::Reader> {
    let bindings: Vec<_> = keybinds
        .iter()
        .enumerate()
        .filter_map(|(index, bind)| Some((bind.gamepad?, action(index))))
        .collect();
    if navigation || !bindings.is_empty() {
        linux::Reader::start(socket, &bindings)
    } else {
        None
    }
}

pub(super) fn run<A>(
    mut cmd: Command,
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
    mut run: impl FnMut(&mut Command) -> Result<Output>,
) -> Result<Output> {
    #[cfg(target_os = "linux")]
    if navigation || keybinds.iter().any(|bind| bind.gamepad.is_some()) {
        match socket_directory() {
            Ok(dir) => {
                let socket = dir.path().join("input.sock");
                // fzf's socket is private to this process' temporary directory.
                cmd.arg("--listen").arg(&socket).env_remove("FZF_API_KEY");
                return {
                    let _reader = listen(&socket, navigation, keybinds, action);
                    run(&mut cmd)
                };
            }
            Err(error) if crate::ui::is_debug_enabled() => {
                eprintln!("Gamepad input unavailable: {error}");
            }
            Err(_) => {}
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = (&mut cmd, navigation, keybinds, action, &mut run);

    run(&mut cmd)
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
        for (navigation, binds, expected) in [
            (false, vec![keyboard], false),
            (true, vec![], true),
            (
                false,
                vec![MenuKeybind::gamepad(GamepadButton::West, "sort", ())],
                true,
            ),
        ] {
            let mut socket_dir = None;
            let output = run(
                Command::new("true"),
                navigation,
                &binds,
                super::super::keybind::compact_action,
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
}
