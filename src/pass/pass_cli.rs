use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result, bail};

fn run_output<const N: usize>(args: [&str; N]) -> Result<Output> {
    run_output_with_input(args, None)
}

/// Point GPG at this process's controlling terminal when there is one.
///
/// `pass` runs with detached stdio here, so GPG cannot infer the terminal on
/// its own. Terminal pinentry programs such as pinentry-curses need `GPG_TTY`;
/// override any inherited value because launchers can carry a stale one (for
/// example, a GUI terminal opened from another terminal).
fn apply_gpg_tty(command: &mut Command, tty: Option<PathBuf>) {
    if let Some(tty) = tty {
        command.env("GPG_TTY", tty);
    }
}

fn controlling_tty_path() -> Option<PathBuf> {
    // Prefer the actual device path from standard streams. `ttyname` on an fd
    // opened from `/dev/tty` reports `/dev/tty`, which pinentry cannot open
    // once it runs outside this process's session.
    for tty in [
        nix::unistd::ttyname(std::io::stdin()).ok(),
        nix::unistd::ttyname(std::io::stdout()).ok(),
        nix::unistd::ttyname(std::io::stderr()).ok(),
    ]
    .into_iter()
    .flatten()
    {
        if tty != Path::new("/dev/tty") {
            return Some(tty);
        }
    }

    controlling_tty_path_from_proc()
}

#[cfg(target_os = "linux")]
fn controlling_tty_path_from_proc() -> Option<PathBuf> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest = stat.rsplit_once(')')?.1;
    let tty_nr: u64 = rest.split_whitespace().nth(4)?.parse().ok()?;
    tty_path_from_nr(tty_nr)
}

#[cfg(not(target_os = "linux"))]
fn controlling_tty_path_from_proc() -> Option<PathBuf> {
    None
}

#[cfg(target_os = "linux")]
fn tty_path_from_nr(tty_nr: u64) -> Option<PathBuf> {
    let major = (tty_nr >> 8) & 0xfff;
    let minor = (tty_nr & 0xff) | ((tty_nr >> 12) & 0xfff00);
    match major {
        136..=143 => {
            let number = (major - 136) * 256 + minor;
            Some(PathBuf::from(format!("/dev/pts/{number}")))
        }
        4 if minor > 0 && minor < 64 => Some(PathBuf::from(format!("/dev/tty{minor}"))),
        _ => None,
    }
}

fn run_output_with_input<const N: usize>(args: [&str; N], input: Option<&[u8]>) -> Result<Output> {
    let display_cmd = args.join(" ");
    let mut command = Command::new("pass");
    command.args(args);
    apply_gpg_tty(&mut command, controlling_tty_path());
    if input.is_some() {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    }

    let output = if let Some(input) = input {
        let mut child = command
            .spawn()
            .with_context(|| format!("Failed to run `pass {display_cmd}`"))?;

        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            stdin
                .write_all(input)
                .with_context(|| format!("Failed to write to `pass {display_cmd}`"))?;
            if !input.ends_with(b"\n") {
                stdin
                    .write_all(b"\n")
                    .with_context(|| format!("Failed to write to `pass {display_cmd}`"))?;
            }
        }

        child
            .wait_with_output()
            .with_context(|| format!("Failed to run `pass {display_cmd}`"))?
    } else {
        command
            .output()
            .with_context(|| format!("Failed to run `pass {display_cmd}`"))?
    };

    if !output.status.success() {
        // pass-otp can include the supplied URI and seed in its error output.
        if input.is_some() {
            bail!("`pass {display_cmd}` failed with status {}", output.status);
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            bail!("`pass {display_cmd}` failed");
        } else {
            bail!("`pass {display_cmd}` failed: {stderr}");
        }
    }

    Ok(output)
}

pub(super) fn run_stdout<const N: usize>(args: [&str; N]) -> Result<Vec<u8>> {
    Ok(run_output(args)?.stdout)
}

pub(super) fn run_status<const N: usize>(args: [&str; N]) -> Result<()> {
    run_output(args)?;
    Ok(())
}

pub(super) fn run_status_with_input<const N: usize>(args: [&str; N], input: &str) -> Result<()> {
    run_output_with_input(args, Some(input.as_bytes()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn gpg_tty(command: &Command) -> Option<&OsStr> {
        command
            .get_envs()
            .find_map(|(key, value)| (key == OsStr::new("GPG_TTY")).then_some(value).flatten())
    }

    #[test]
    fn controlling_tty_overrides_inherited_gpg_tty() {
        let mut command = Command::new("pass");
        command.env("GPG_TTY", "/dev/pts/stale");
        apply_gpg_tty(&mut command, Some(PathBuf::from("/dev/pts/7")));
        assert_eq!(gpg_tty(&command), Some(OsStr::new("/dev/pts/7")));
    }

    #[test]
    fn no_controlling_tty_preserves_inherited_gpg_tty() {
        let mut command = Command::new("pass");
        command.env("GPG_TTY", "/dev/pts/inherited");
        apply_gpg_tty(&mut command, None);
        assert_eq!(gpg_tty(&command), Some(OsStr::new("/dev/pts/inherited")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_tty_nr_paths_decode_pts_and_console() {
        assert_eq!(tty_path_from_nr(0), None);
        assert_eq!(tty_path_from_nr(0x8805), Some(PathBuf::from("/dev/pts/5")));
        assert_eq!(tty_path_from_nr(0x0401), Some(PathBuf::from("/dev/tty1")));
        assert_eq!(tty_path_from_nr(0x0440), None);
    }
}
