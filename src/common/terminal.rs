/// Common terminal launching, backed by the shared instantOS policy.
use anyhow::{Context, Result};
use instantos_terminal::Launcher;
use std::path::PathBuf;
use std::process::Command;

use crate::common::distro::OperatingSystem;
use crate::common::shell::{is_appimage, resolve_current_binary};

fn menu_terminal_args(
    module: &str,
    extra_args: &[String],
    debug: bool,
    appimage_extract_and_run: bool,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();

    // The AppImage runtime consumes this before the CLI parser sees it. In
    // SteamOS Game Mode FUSE is unavailable, so a nested launch from the
    // terminal needs to extract and run as well.
    if appimage_extract_and_run {
        args.push("--appimage-extract-and-run".to_string());
    }

    if debug {
        args.push("--debug".to_string());
    }

    args.push(module.to_string());
    args.push("menu".to_string());
    args.extend_from_slice(extra_args);
    args
}

fn menu_terminal_target(
    module: &str,
    extra_args: &[String],
    debug: bool,
) -> (PathBuf, Vec<String>) {
    let appimage_extract_and_run =
        is_appimage() && OperatingSystem::detect() == OperatingSystem::SteamOS;
    (
        resolve_current_binary(),
        menu_terminal_args(module, extra_args, debug, appimage_extract_and_run),
    )
}

fn menu_terminal_launcher(
    module: &str,
    title: &str,
    extra_args: &[String],
    debug: bool,
    fullscreen: bool,
) -> Launcher {
    let (binary, args) = menu_terminal_target(module, extra_args, debug);
    let launcher = Launcher::new(binary.as_os_str())
        .app_id(format!("ins-{module}"))
        .title(title)
        .args(&args);
    if fullscreen {
        launcher.fullscreen()
    } else {
        launcher
    }
}

/// Launch a menu subcommand (`ins <module> menu`) in a detached GUI terminal.
///
/// This is the shared implementation behind `--gui` on menu commands.
/// `module` is the top-level subcommand name (e.g. "game", "dot", "video").
/// `extra_args` are any additional CLI arguments forwarded to the menu
/// (e.g. a game name).
pub fn launch_menu_in_terminal(
    module: &str,
    title: &str,
    extra_args: &[String],
    debug: bool,
) -> Result<()> {
    menu_terminal_launcher(module, title, extra_args, debug, false)
        .spawn_detached()
        .map(|_| ())
        .map_err(Into::into)
}

/// Keep this process alive as the GUI terminal for a menu subcommand.
///
/// Launchers such as Steam treat the lifetime of the top-level process as the
/// application session. Returning immediately after detaching a terminal makes
/// Steam consider the shortcut closed and tear down the new window. A
/// supervised launch keeps the shortcut alive until the terminal closes and
/// reaps detached terminal helpers (such as Konsole's container pause process)
/// so Steam sees a clean session exit instead of a lingering process tree.
pub fn launch_menu_in_terminal_exec(
    module: &str,
    title: &str,
    extra_args: &[String],
    debug: bool,
    fullscreen: bool,
) -> Result<()> {
    let error =
        menu_terminal_launcher(module, title, extra_args, debug, fullscreen).exec_supervised();
    Err(anyhow::anyhow!("Failed to launch terminal: {error}"))
}

/// Run a TUI program (like cfdisk) from within an async context
///
/// Older TUI programs have issues when launched from within tokio's async runtime
/// because they can't properly acquire the terminal. This function works around
/// this by:
/// 1. Using tokio::task::spawn_blocking to run in a sync context
/// 2. Explicitly opening /dev/tty for stdin/stdout/stderr
/// 3. Handling SIGINT to allow graceful cancellation
///
/// Modern programs like fzf don't need this workaround.
///
/// # Arguments
/// * `program` - The program name (e.g., "cfdisk")
/// * `args` - Arguments to pass to the program
///
/// # Returns
/// * `Ok(true)` - Program exited successfully
/// * `Ok(false)` - Program was cancelled (Ctrl+C or non-zero exit)
/// * `Err` - Failed to run the program
///
/// # Example
/// ```ignore
/// if run_tui_program("cfdisk", &["/dev/sda"]).await? {
///     println!("cfdisk completed successfully");
/// }
/// ```
pub async fn run_tui_program(program: &str, args: &[&str]) -> Result<bool> {
    use std::fs::OpenOptions;
    use std::process::Stdio;

    let program = program.to_string();
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();

    // Register signal handler BEFORE spawning child to catch Ctrl+C
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;

    // Use spawn_blocking to run in a sync context
    // This avoids async runtime interference with terminal control
    let child_task = tokio::task::spawn_blocking(move || {
        // Open /dev/tty explicitly to ensure we have a valid terminal
        // This fixes issues where sudo/tokio might interfere with stdin/stdout inheritance
        let tty = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .context("Failed to open /dev/tty - are you running from a terminal?")?;

        // We need separate handles for each stream
        let tty_in = tty
            .try_clone()
            .context("Failed to clone tty handle for stdin")?;
        let tty_out = tty
            .try_clone()
            .context("Failed to clone tty handle for stdout")?;
        let tty_err = tty
            .try_clone()
            .context("Failed to clone tty handle for stderr")?;

        let mut child = Command::new(&program)
            .args(&args)
            .stdin(Stdio::from(tty_in))
            .stdout(Stdio::from(tty_out))
            .stderr(Stdio::from(tty_err))
            .spawn()
            .with_context(|| format!("Failed to spawn {}", program))?;

        // Wait for the program to complete
        let status = child
            .wait()
            .with_context(|| format!("Failed to wait for {}", program))?;

        Ok::<bool, anyhow::Error>(status.success())
    });

    tokio::select! {
        res = child_task => {
            match res {
                Ok(Ok(success)) => Ok(success),
                Ok(Err(e)) => Err(e),
                Err(e) => Err(anyhow::anyhow!("Task join error: {}", e)),
            }
        }
        _ = sigint.recv() => {
            // User pressed Ctrl+C
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_terminal_args_put_appimage_and_debug_before_command() {
        let extra = vec!["--from-steam".to_string()];
        assert_eq!(
            menu_terminal_args("game", &extra, true, true),
            vec![
                "--appimage-extract-and-run",
                "--debug",
                "game",
                "menu",
                "--from-steam",
            ]
        );
        assert_eq!(
            menu_terminal_args("game", &[], false, false),
            vec!["game", "menu"]
        );
    }

    #[test]
    fn menu_launcher_builds_valid_konsole_arguments() {
        let extra = vec!["--from-steam".to_string()];
        let launcher = menu_terminal_launcher("game", "Game Menu", &extra, false, false);
        let command = launcher.command_for("konsole");
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().to_string())
            .collect();

        assert!(!args.iter().any(|arg| arg == "--class"), "{args:?}");
        assert_eq!(
            &args[..5],
            ["--separate", "--nofork", "-p", "tabtitle=Game Menu", "-e"]
        );
        assert!(args[args.len() - 3..].iter().map(String::as_str).eq([
            "game",
            "menu",
            "--from-steam"
        ]));
    }

    #[test]
    fn menu_launcher_requests_konsole_fullscreen_in_game_mode() {
        let extra = vec!["--from-steam".to_string()];
        let launcher = menu_terminal_launcher("game", "Game Menu", &extra, false, true);
        let command = launcher.command_for("konsole");
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().to_string())
            .collect();

        assert_eq!(
            &args[..6],
            [
                "--separate",
                "--nofork",
                "--fullscreen",
                "-p",
                "tabtitle=Game Menu",
                "-e",
            ]
        );
    }
}
