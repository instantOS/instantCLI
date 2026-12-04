use serde::{Deserialize, Serialize};
use std::env;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DisplayServer {
    /// Wayland display server
    Wayland,
    /// X11 display server
    X11,
    /// Unknown or unsupported display server
    Unknown,
}

impl DisplayServer {
    pub fn detect() -> Self {
        // instantWM exports its selected backend to direct children. If that
        // detail is unavailable, continue with the standard session variables
        // instead of treating an ambiguous INSTANTWM marker as X11.
        if let Ok(backend) = env::var("INSTANTWM_BACKEND") {
            if backend.starts_with("wayland") {
                return DisplayServer::Wayland;
            }
            if backend == "x11" {
                return DisplayServer::X11;
            }
        }

        // Fast path: check sway env var (sway sets SWAYSOCK)
        if env::var("SWAYSOCK").is_ok() {
            return DisplayServer::Wayland;
        }

        // Fast path: check i3 env var (i3 sets I3SOCK)
        if env::var("I3SOCK").is_ok() {
            return DisplayServer::X11;
        }

        // Fast path: check Hyprland socket
        if env::var("HYPRLAND_SOCKET").is_ok() || env::var("HYPRLAND_INSTANCE_SIGNATURE").is_ok() {
            return DisplayServer::Wayland;
        }

        // Check XDG_SESSION_TYPE (most reliable for session type)
        if let Ok(session_type) = env::var("XDG_SESSION_TYPE") {
            match session_type.to_lowercase().as_str() {
                "wayland" => return DisplayServer::Wayland,
                "x11" => return DisplayServer::X11,
                _ => {}
            }
        }

        // Check WAYLAND_DISPLAY environment variable
        if env::var("WAYLAND_DISPLAY").is_ok() {
            return DisplayServer::Wayland;
        }

        // Check DISPLAY environment variable
        if env::var("DISPLAY").is_ok() {
            return DisplayServer::X11;
        }

        // Slow fallback: check for running processes
        if Self::is_wayland_process_running() {
            return DisplayServer::Wayland;
        }

        if Self::is_x11_process_running() {
            return DisplayServer::X11;
        }

        DisplayServer::Unknown
    }

    /// Select a clipboard backend using the display endpoints in this process.
    /// A reachable Wayland socket wins over stale session metadata and XWayland.
    pub fn detect_reachable() -> Self {
        let wayland = env::var("WAYLAND_DISPLAY")
            .ok()
            .filter(|display| !display.is_empty());
        let x11 = env::var_os("DISPLAY").is_some_and(|display| !display.is_empty());
        Self::clipboard_backend(wayland.as_deref().map(wayland_socket_reachable), x11)
    }

    fn clipboard_backend(wayland_reachable: Option<Option<bool>>, has_x11_display: bool) -> Self {
        match wayland_reachable {
            Some(Some(true) | None) => Self::Wayland,
            _ if has_x11_display => Self::X11,
            _ => Self::Unknown,
        }
    }

    fn is_wayland_process_running() -> bool {
        let wayland_processes = [
            "sway",
            "hyprland",
            "river",
            "wayfire",
            "labwc",
            "instantwm",
            "instantwm-wayland",
        ];

        for process in &wayland_processes {
            if Self::is_process_running(process) {
                return true;
            }
        }
        false
    }

    fn is_x11_process_running() -> bool {
        let x11_processes = [
            "i3",
            "openbox",
            "awesome",
            "bspwm",
            "dwm",
            "xmonad",
            "instantwm",
        ];

        for process in &x11_processes {
            if Self::is_process_running(process) {
                return true;
            }
        }
        false
    }

    fn is_process_running(process_name: &str) -> bool {
        // Try pgrep first (most reliable)
        if let Ok(output) = Command::new("pgrep").arg(process_name).output()
            && !output.stdout.is_empty()
        {
            return true;
        }

        // Try ps as fallback
        if let Ok(output) = Command::new("ps").arg("aux").output() {
            let output_str = String::from_utf8_lossy(&output.stdout);
            if output_str.contains(process_name) {
                return true;
            }
        }

        false
    }

    pub fn is_wayland(&self) -> bool {
        matches!(self, DisplayServer::Wayland)
    }

    pub fn is_x11(&self) -> bool {
        matches!(self, DisplayServer::X11)
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self, DisplayServer::Unknown)
    }

    pub fn get_clipboard_command(&self) -> (&'static str, Vec<&'static str>) {
        match self {
            DisplayServer::Wayland => ("wl-paste", vec![]),
            DisplayServer::X11 => ("xclip", vec!["-selection", "clipboard", "-o"]),
            DisplayServer::Unknown => ("wl-paste", vec![]), // Default to Wayland
        }
    }

    pub fn is_desktop_session(&self) -> bool {
        !self.is_unknown()
    }
}

/// Whether the compositor named by a `WAYLAND_DISPLAY` value accepts
/// connections. `None` when the value cannot be resolved to a socket path.
///
/// This connects to the compositor, so it is meant for diagnostics (e.g. a
/// stale environment inherited from an earlier session), never for `detect`.
pub fn wayland_socket_reachable(display: &str) -> Option<bool> {
    if display.is_empty() {
        return None;
    }
    let path = PathBuf::from(display);
    let socket = if path.is_absolute() {
        path
    } else {
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join(path)
    };
    Some(socket_reachable(&socket))
}

fn socket_reachable(socket: &Path) -> bool {
    UnixStream::connect(socket).is_ok()
}

impl std::fmt::Display for DisplayServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            DisplayServer::Wayland => "Wayland",
            DisplayServer::X11 => "X11",
            DisplayServer::Unknown => "Unknown",
        };
        write!(f, "{}", name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn test_display_server_detection() {
        let server = DisplayServer::detect();
        // We can't test the exact result since it depends on the environment
        // but we can test that it returns a valid variant
        match server {
            DisplayServer::Wayland | DisplayServer::X11 | DisplayServer::Unknown => {
                // Test passes
            }
        }
    }

    #[test]
    fn stale_wayland_sockets_are_detected() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("wayland-test");

        let listener = UnixListener::bind(&socket).unwrap();
        assert!(socket_reachable(&socket));

        // A compositor that exited leaves its socket file behind.
        drop(listener);
        assert!(socket.exists());
        assert!(!socket_reachable(&socket));

        assert!(!socket_reachable(&dir.path().join("missing")));
    }

    #[test]
    fn test_display_server_name() {
        assert_eq!(DisplayServer::Wayland.to_string(), "Wayland");
        assert_eq!(DisplayServer::X11.to_string(), "X11");
        assert_eq!(DisplayServer::Unknown.to_string(), "Unknown");
    }

    #[test]
    fn test_wayland_detection() {
        assert!(DisplayServer::Wayland.is_wayland());
        assert!(!DisplayServer::Wayland.is_x11());
        assert!(!DisplayServer::Wayland.is_unknown());
    }

    #[test]
    fn test_x11_detection() {
        assert!(DisplayServer::X11.is_x11());
        assert!(!DisplayServer::X11.is_wayland());
        assert!(!DisplayServer::X11.is_unknown());
    }

    #[test]
    fn test_unknown_detection() {
        assert!(DisplayServer::Unknown.is_unknown());
        assert!(!DisplayServer::Unknown.is_wayland());
        assert!(!DisplayServer::Unknown.is_x11());
    }

    #[test]
    fn test_clipboard_commands() {
        let wayland_cmd = DisplayServer::Wayland.get_clipboard_command();
        assert_eq!(wayland_cmd.0, "wl-paste");
        assert!(wayland_cmd.1.is_empty());

        let x11_cmd = DisplayServer::X11.get_clipboard_command();
        assert_eq!(x11_cmd.0, "xclip");
        assert_eq!(x11_cmd.1, vec!["-selection", "clipboard", "-o"]);
    }

    #[test]
    fn test_desktop_session() {
        assert!(DisplayServer::Wayland.is_desktop_session());
        assert!(DisplayServer::X11.is_desktop_session());
        assert!(!DisplayServer::Unknown.is_desktop_session());
    }

    #[test]
    fn clipboard_backend_uses_display_endpoints() {
        for available in [Some(true), None] {
            assert_eq!(
                DisplayServer::clipboard_backend(Some(available), true),
                DisplayServer::Wayland
            );
        }
        assert_eq!(
            DisplayServer::clipboard_backend(Some(Some(false)), true),
            DisplayServer::X11
        );
        assert_eq!(
            DisplayServer::clipboard_backend(None, true),
            DisplayServer::X11
        );
        assert_eq!(
            DisplayServer::clipboard_backend(Some(Some(false)), false),
            DisplayServer::Unknown
        );
        assert_eq!(
            DisplayServer::clipboard_backend(None, false),
            DisplayServer::Unknown
        );
    }
}
