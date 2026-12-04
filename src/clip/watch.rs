//! Capture dispatcher run by `ins-clip.service`.

use std::os::unix::process::CommandExt as _;
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::common::display_server::DisplayServer;

/// Start the capture loop for the active session type.
///
/// The unit can be started before `ins autostart` imports the session
/// environment into the user manager. Returning an error instead of idling lets
/// `Restart=on-failure` retry until the display variables appear.
pub fn run() -> Result<()> {
    match DisplayServer::detect_reachable() {
        DisplayServer::X11 => super::x11_watch::run(),
        DisplayServer::Wayland => run_wayland(),
        DisplayServer::Unknown => bail!(
            "the graphical session environment is not available yet \
             (no usable DISPLAY or WAYLAND_DISPLAY); waiting for it to be imported"
        ),
    }
}

/// Store one clipboard change.
///
/// `wl-paste --watch` pipes the content in and sets `CLIPBOARD_STATE` and
/// `CLIPBOARD_TYPE`, which cliphist understands and which are inherited by the
/// `cliphist store` child.
pub fn store() -> Result<()> {
    use std::io::{self, Read};

    announce_ready()?;
    let mut input = io::stdin().lock();
    if std::env::var("CLIPBOARD_STATE").as_deref() == Ok("sensitive") {
        io::copy(&mut input, &mut io::sink())?;
        return Ok(());
    }
    let mut data = Vec::new();
    input
        .read_to_end(&mut data)
        .context("Failed to read the clipboard content")?;
    super::history::store(&data)
}

pub(super) fn announce_ready() -> Result<()> {
    if std::env::var_os("NOTIFY_SOCKET").is_none() {
        return Ok(());
    }
    // Wayland invokes this command for every selection. Notify once per
    // service start and use systemd-notify to wait for manager acknowledgement.
    let ready = std::env::var_os("RUNTIME_DIRECTORY")
        .map(|dir| std::path::PathBuf::from(dir).join("ready"));
    if ready.as_ref().is_some_and(|path| path.exists()) {
        return Ok(());
    }
    let status = Command::new("systemd-notify")
        .arg("--ready")
        .status()
        .context("Failed to report clipboard capture readiness")?;
    anyhow::ensure!(status.success(), "systemd-notify failed with {status}");
    if let Some(path) = ready {
        std::fs::write(path, [])?;
    }
    Ok(())
}

/// Replace this process with `wl-paste`, which watches the Wayland selection
/// and runs `ins clip store` for every change.
fn run_wayland() -> Result<()> {
    let executable = std::env::current_exe().context("Failed to locate the ins executable")?;
    let error = Command::new("wl-paste")
        .arg("--watch")
        .arg(&executable)
        .args(["clip", "store"])
        .exec();
    Err(error).context("Failed to start wl-paste")
}
