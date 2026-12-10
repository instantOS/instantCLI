use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use nix::libc;
use nix::poll::{PollFd, PollFlags, poll};

use crate::assist::utils::get_clipboard_content;
use crate::common::display_server::DisplayServer;

use super::config::{DEFAULT_CLIPBOARD_TIMEOUT_SECS, PassConfig};

/// Look for a complete, valid TOTP or HOTP URI on the clipboard.
pub(super) fn clipboard_otp_uri() -> Option<String> {
    let display_server = DisplayServer::detect();
    if !display_server.is_desktop_session() {
        return None;
    }

    let content = get_clipboard_content(&display_server).ok()?;
    let uri = content
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("otpauth://") && super::otp::OtpAuth::parse(line).is_ok())?;
    Some(uri.to_string())
}

/// Check that this session can own a clipboard selection.
///
/// HOTP code generation advances the stored counter, so callers must verify
/// that a code can be delivered before consuming one.
pub(super) fn ensure_clipboard_target() -> Result<DisplayServer> {
    let display = DisplayServer::detect_reachable();
    ensure!(
        display.is_desktop_session(),
        "No graphical clipboard is available"
    );
    Ok(display)
}

/// Copy a secret and return its expiry time, if enabled.
pub(super) fn copy_secret_to_clipboard(data: &[u8]) -> Result<Option<u64>> {
    let display = ensure_clipboard_target()?;

    let timeout = configured_timeout();
    let mut command =
        Command::new(std::env::current_exe().context("Failed to locate the ins executable")?);
    command.args(["pass", "own-clipboard", "--after", &timeout.to_string()]);
    if display.is_wayland() {
        command.arg("--wayland");
    }

    // Detach so closing the picker or terminal leaves the owner available.
    unsafe {
        command.pre_exec(|| {
            nix::unistd::setsid()
                .map(|_| ())
                .map_err(std::io::Error::from)
        });
    }
    let mut owner = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Failed to start the sensitive clipboard owner")?;

    if let Err(error) = wait_for_owner(&mut owner, data) {
        let _ = owner.kill();
        let _ = owner.wait();
        return Err(error);
    }
    Ok((timeout != 0).then_some(timeout))
}

fn wait_for_owner(owner: &mut Child, data: &[u8]) -> Result<()> {
    owner
        .stdin
        .take()
        .context("Missing clipboard owner input")?
        .write_all(data)
        .context("Failed to send data to the clipboard owner")?;

    let output = owner
        .stdout
        .take()
        .context("Missing clipboard owner output")?;
    use std::os::fd::AsFd as _;
    let mut fds = [PollFd::new(output.as_fd(), PollFlags::POLLIN)];
    ensure!(
        poll(&mut fds, 8_000u16)? != 0,
        "Clipboard owner did not become ready"
    );
    let mut response = String::new();
    BufReader::new(output).read_line(&mut response)?;
    match response.trim() {
        "ready" => Ok(()),
        "" => bail!("Clipboard owner exited before acquiring the selection"),
        error => bail!("{error}"),
    }
}

fn configured_timeout() -> u64 {
    match PassConfig::load() {
        Ok(config) => config.clipboard_timeout_secs,
        Err(error) => {
            eprintln!(
                "Could not read the pass config, using the default \
                 {DEFAULT_CLIPBOARD_TIMEOUT_SECS}s clipboard timeout: {error:#}"
            );
            DEFAULT_CLIPBOARD_TIMEOUT_SECS
        }
    }
}

pub(super) fn run_clipboard_owner(after: u64, wayland: bool) -> Result<()> {
    let mut data = Vec::new();
    std::io::stdin()
        .read_to_end(&mut data)
        .context("Failed to read sensitive clipboard data")?;
    let timeout = (after != 0).then(|| Duration::from_secs(after));
    let result = if wayland {
        own_wayland(&data, timeout)
    } else {
        super::clipboard_x11::own(&data, timeout)
    };
    if let Err(error) = &result {
        let _ = writeln!(std::io::stdout(), "{error:#}");
    }
    result
}

pub(super) fn report_ready() -> Result<()> {
    let mut output = std::io::stdout().lock();
    writeln!(output, "ready")?;
    output.flush()?;
    Ok(())
}

fn own_wayland(data: &[u8], timeout: Option<Duration>) -> Result<()> {
    // This text MIME type identifies this copy without reading the selection.
    // wl-copy also offers its standard text types for ordinary paste targets.
    let mime = format!("text/x-instant-pass-{:032x}", rand::random::<u128>());
    let mut command = Command::new("wl-copy");
    command
        .args(["--foreground", "--sensitive", "--type", &mime])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let owner_pid = nix::unistd::getpid();
    unsafe {
        command.pre_exec(move || {
            // An interrupted helper must not leave the selection owner behind.
            // Use libc because nix's prctl wrapper is only available on Linux.
            if libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
            ) == -1
            {
                return Err(std::io::Error::last_os_error());
            }
            if nix::unistd::getppid() != owner_pid {
                return Err(std::io::Error::other("clipboard supervisor exited"));
            }
            Ok(())
        });
    }
    let mut owner = command.spawn().context("Failed to start wl-copy")?;
    let result = serve_wayland(&mut owner, data, &mime, timeout);
    // Only the wl-copy instance for this selection is ever terminated.
    if owner.try_wait()?.is_none() {
        let _ = owner.kill();
        owner.wait()?;
    }
    result
}

fn serve_wayland(
    owner: &mut Child,
    data: &[u8],
    mime: &str,
    timeout: Option<Duration>,
) -> Result<()> {
    owner
        .stdin
        .take()
        .context("Missing wl-copy input")?
        .write_all(data)?;

    let started = Instant::now();
    loop {
        if let Some(status) = owner.try_wait()? {
            bail!(
                "wl-copy exited before acquiring the selection ({status}). +                 Copying secrets requires wl-clipboard 2.3.0 or newer."
            );
        }
        let output = Command::new("timeout")
            .args(["0.5", "wl-paste", "--list-types"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .context("Failed to verify the Wayland selection")?;
        if output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|value| value == mime)
        {
            break;
        }
        ensure!(
            started.elapsed() < Duration::from_secs(5),
            "wl-copy did not acquire the Wayland selection"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    let acquired = Instant::now();
    report_ready()?;

    let Some(timeout) = timeout else {
        owner.wait()?;
        return Ok(());
    };
    while owner.try_wait()?.is_none() {
        let remaining = timeout.saturating_sub(acquired.elapsed());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
    Ok(())
}
