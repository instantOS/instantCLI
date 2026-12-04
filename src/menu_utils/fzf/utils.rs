//! Utility functions for FZF wrapper

use anyhow::Result;
use crossterm::terminal;
use std::io::ErrorKind;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};

static LEGACY_PREVIEW_WRAP: AtomicBool = AtomicBool::new(false);

/// Base fzf invocation used by every wrapper path: a plain `fzf` command with
/// `FZF_DEFAULT_OPTS` cleared so user/system-wide options cannot inject
/// unsupported flags.
pub(crate) fn base_fzf_command() -> Command {
    let mut cmd = Command::new("fzf");
    cmd.env_remove("FZF_DEFAULT_OPTS");
    // fzf otherwise executes previews and bindings with `$SHELL -c`, which
    // breaks our POSIX shell snippets when the user's shell is fish.
    cmd.arg("--with-shell").arg("bash -c");
    cmd
}

/// Try native word wrapping first. A rejected preview option is reported
/// before fzf reads any input or shows the menu.
pub(super) fn run_with_preview_wrap(
    mut cmd: Command,
    mut run: impl FnMut(&mut Command) -> Result<Output>,
) -> Result<Output> {
    if !cmd.get_args().any(|arg| legacy_preview_arg(arg).is_some()) {
        return run(&mut cmd);
    }
    if !LEGACY_PREVIEW_WRAP.load(Ordering::Relaxed) {
        let output = run(&mut cmd)?;
        if !rejects_word_wrap(&output) {
            return Ok(output);
        }
        LEGACY_PREVIEW_WRAP.store(true, Ordering::Relaxed);
    }

    let mut fallback = Command::new(cmd.get_program());
    for arg in cmd.get_args() {
        fallback.arg(legacy_preview_arg(arg).map_or(arg, std::ffi::OsStr::new));
    }
    for (name, value) in cmd.get_envs() {
        if let Some(value) = value {
            fallback.env(name, value);
        } else {
            fallback.env_remove(name);
        }
    }
    if let Some(dir) = cmd.get_current_dir() {
        fallback.current_dir(dir);
    }
    run(&mut fallback)
}

fn legacy_preview_arg(arg: &std::ffi::OsStr) -> Option<&'static str> {
    match arg.to_str()? {
        "--preview-window=wrap-word" => Some("--preview-window=wrap"),
        "--preview-window=down:50%:wrap-word" => Some("--preview-window=down:50%:wrap"),
        "--preview-window=right:50%:wrap-word" => Some("--preview-window=right:50%:wrap"),
        _ => None,
    }
}

fn rejects_word_wrap(output: &Output) -> bool {
    output.status.code() == Some(2)
        && String::from_utf8_lossy(&output.stderr)
            .lines()
            .any(|line| line.trim() == "invalid preview window option: wrap-word")
}

/// Get terminal dimensions (columns, rows) using crossterm.
pub(crate) fn get_terminal_dimensions() -> Option<(u16, u16)> {
    match terminal::size() {
        Ok((cols, rows)) if cols > 0 && rows > 0 => Some((cols, rows)),
        _ => {
            // Fallback to environment variables
            let cols = std::env::var("COLUMNS").ok()?.parse::<u16>().ok()?;
            let rows = std::env::var("LINES").ok()?.parse::<u16>().ok()?;
            if cols > 0 && rows > 0 {
                Some((cols, rows))
            } else {
                None
            }
        }
    }
}

/// Responsive layout settings for fzf based on terminal dimensions.
pub(crate) struct ResponsiveLayout {
    /// The preview window argument (e.g., "--preview-window=down:50%")
    pub preview_window: &'static str,
    /// The margin argument value (e.g., "2%,2%")
    pub margin: &'static str,
    /// Conservative width available to list-pane content after margins and
    /// an optional side preview.
    pub list_width: usize,
}

/// Get the responsive layout settings based on terminal dimensions.
/// Returns appropriate preview window and margin settings:
/// - For narrow (<60 cols) or square-ish (aspect ratio <2:1) terminals:
///   - Preview at bottom, reduced vertical margins (2%) to maximize space
/// - For wide terminals with aspect ratio >=2:1:
///   - Preview on right, larger vertical margins (10%) for visual balance
/// - Falls back to bottom layout if terminal size cannot be detected
pub(crate) fn get_responsive_layout() -> ResponsiveLayout {
    responsive_layout_for_dimensions(get_terminal_dimensions())
}

fn responsive_layout_for_dimensions(dimensions: Option<(u16, u16)>) -> ResponsiveLayout {
    if let Some((cols, rows)) = dimensions {
        let ratio = cols as f32 / rows as f32;
        // Use bottom if: too narrow (<60 cols) OR aspect ratio <2:1
        if cols < 60 || ratio < 2.0 {
            ResponsiveLayout {
                preview_window: "--preview-window=down:50%:wrap-word",
                margin: "2%,2%", // Minimal vertical margins for stacked layout
                list_width: usize::from(cols).saturating_sub(4),
            }
        } else {
            ResponsiveLayout {
                preview_window: "--preview-window=right:50%:wrap-word",
                margin: "10%,2%", // More vertical margin when side-by-side layout allows it
                list_width: usize::from(cols / 2).saturating_sub(4),
            }
        }
    } else {
        // Fallback to down if terminal size can't be detected - safer for narrow terminals
        ResponsiveLayout {
            preview_window: "--preview-window=down:50%:wrap-word",
            margin: "2%,2%",
            list_width: 76,
        }
    }
}

/// Re-execute the current command replacing the current process execution
fn re_execute_current_process() {
    eprintln!("Automatically retrying the command...\n");
    if let Ok(exe) = std::env::current_exe() {
        let child = std::process::Command::new(exe)
            .args(std::env::args().skip(1))
            .spawn();
        match child {
            Ok(mut c) => {
                let status = c.wait();
                match status {
                    Ok(s) => std::process::exit(s.code().unwrap_or(0)),
                    Err(_) => std::process::exit(1),
                }
            }
            Err(_) => std::process::exit(1),
        }
    } else {
        std::process::exit(1);
    }
}

/// Install `fzf` with the host's own package manager.
///
/// Any supported host may lack `fzf`: the live ISO ships without it, and it is
/// not in a default install on a running Arch or instantOS system. Without it
/// every dialog in `ins`, including the one that would ask permission to
/// install anything, fails immediately — so this bootstrap is not gated on any
/// particular profile. The manager is resolved from the detected operating
/// system rather than hard-coded to pacman.
///
/// Deliberately *not* routed through `ensure_all`: that prompts through an fzf
/// dialog, and fzf is the thing that is missing. Only the mise fallback below
/// remains a non-package-manager path, and the ordering (package manager, then
/// mise) is unchanged.
fn try_setup_fzf_with_package_manager() -> bool {
    let manager = match crate::common::distro::OperatingSystem::detect().native_package_manager() {
        Some(manager) => manager,
        None => return false,
    };

    let on_live_iso = crate::common::distro::is_live_iso();
    eprintln!(
        "\n{} Attempting to install fzf using {:?}...",
        if on_live_iso {
            "Running on a live ISO."
        } else {
            "fzf is required for interactive menus."
        },
        manager
    );
    match crate::common::package::install_package_names(manager, &["fzf"]) {
        Ok(_) => {
            eprintln!("\nSuccessfully installed fzf via {manager:?}!");
            true
        }
        Err(e) => {
            eprintln!("Warning: Failed to install fzf via {manager:?}: {}", e);
            false
        }
    }
}

/// Try setting up fzf using mise if installed and activated
fn try_setup_fzf_with_mise() -> bool {
    let home = dirs::home_dir();
    let mise_path = home.as_ref().map(|h| h.join(".local/bin/mise"));
    let mise_installed =
        which::which("mise").is_ok() || mise_path.as_ref().map(|p| p.exists()).unwrap_or(false);
    let mise_activated = std::env::var("MISE_SHELL").is_ok();

    if mise_installed && mise_activated {
        let mise_bin = if which::which("mise").is_ok() {
            std::path::PathBuf::from("mise")
        } else {
            mise_path.unwrap()
        };

        eprintln!("\nDetecting mise is installed and activated.");
        eprintln!("Attempting to install/setup a recent version of fzf using mise...");
        eprintln!("Running: {:?} use -g fzf\n", mise_bin);

        let status = std::process::Command::new(&mise_bin)
            .arg("use")
            .arg("-g")
            .arg("fzf")
            .status();

        match status {
            Ok(s) if s.success() => {
                eprintln!("\nSuccessfully set up a recent version of fzf via mise!");
                return true;
            }
            Ok(s) => {
                eprintln!("Warning: mise failed with exit status: {}", s);
            }
            Err(e) => {
                eprintln!("Warning: Failed to execute mise: {}", e);
            }
        }
    }
    false
}

fn is_old_fzf_error(stderr: &str) -> bool {
    [
        "unknown option",
        "invalid option",
        "invalid preview window option",
        "invalid color specification",
        "unrecognized option",
    ]
    .iter()
    .any(|marker| stderr.contains(marker))
}

/// Handle errors indicating an old fzf version and try to recover/setup fzf
pub(crate) fn handle_old_fzf_error(stderr: &[u8]) {
    let stderr_str = String::from_utf8_lossy(stderr);
    if is_old_fzf_error(&stderr_str) {
        if try_setup_fzf_with_package_manager() {
            re_execute_current_process();
        }

        if try_setup_fzf_with_mise() {
            re_execute_current_process();
        }

        eprintln!("\n{}\n", "=".repeat(70));
        eprintln!("ERROR: Your fzf version is too old");
        eprintln!("{}\n", "=".repeat(70));
        eprintln!("This program requires fzf 0.66.x or newer.");
        eprintln!("Your current fzf version does not support required options.\n");
        eprintln!("To upgrade fzf, we recommend using mise:");
        eprintln!("  https://mise.jdx.dev/\n");
        eprintln!("Install mise and then run:");
        eprintln!("  mise use -g fzf@latest\n");
        eprintln!("Error details: {}", stderr_str.trim());
        eprintln!("{}\n", "=".repeat(70));
        std::process::exit(1);
    }
}

/// Handle spawn error indicating fzf is not installed and try to recover/setup fzf
pub(crate) fn handle_fzf_spawn_error(error: &std::io::Error) {
    if error.kind() == ErrorKind::NotFound {
        if try_setup_fzf_with_package_manager() {
            re_execute_current_process();
        }

        if try_setup_fzf_with_mise() {
            re_execute_current_process();
        }

        eprintln!("\n{}\n", "=".repeat(70));
        eprintln!("ERROR: fzf is not installed");
        eprintln!("{}\n", "=".repeat(70));
        eprintln!("This program requires fzf to display interactive menus.\n");
        eprintln!("To install fzf, we recommend using mise:");
        eprintln!("  https://mise.jdx.dev/\n");
        eprintln!("Install mise and then run:");
        eprintln!("  mise use -g fzf@latest\n");
        eprintln!("Alternatively, install fzf directly:");
        eprintln!("  https://github.com/junegunn/fzf#installation\n");
        eprintln!("{}\n", "=".repeat(70));
        std::process::exit(1);
    }
}

pub(crate) fn log_fzf_failure(
    stderr: &[u8],
    exit_code: Option<i32>,
    mut emit_debug: impl FnMut(&str, &str),
) {
    let stderr_str = String::from_utf8_lossy(stderr);
    let code_str = exit_code
        .map(|c| format!("exit code {}", c))
        .unwrap_or_else(|| "unknown".to_string());

    emit_debug(
        "fzf.execution_failed",
        &format!("FZF execution failed ({}): {}", code_str, stderr_str.trim()),
    );
}

/// Extract the icon's colored background from display text and create matching padding.
/// The icon format is: \x1b[48;2;R;G;Bm\x1b[38;2;r;g;bm  {icon}  \x1b[49;39m ...
/// Returns (top_padding, bottom_padding_with_shadow) where the bottom padding has a
/// subtle darkened shadow effect using a Unicode lower block character.
pub(crate) fn extract_icon_padding(display: &str) -> (String, String) {
    // Look for ANSI 24-bit background color code: \x1b[48;2;R;G;Bm
    if let Some(start) = display.find("\x1b[48;2;") {
        // Find the end of the color code (the 'm')
        if let Some(end_offset) = display[start..].find('m') {
            let bg_code = &display[start..start + end_offset + 1];
            // Parse RGB values to create a darkened version for the shadow
            let rgb_part = &display[start + 7..start + end_offset]; // "R;G;B"
            let parts: Vec<&str> = rgb_part.split(';').collect();

            let reset = "\x1b[49;39m";
            let top_padding = format!("  {bg_code}       {reset}");

            // Create shadow effect using lower block character with darkened foreground
            if parts.len() == 3
                && let (Ok(r), Ok(g), Ok(b)) = (
                    parts[0].parse::<u8>(),
                    parts[1].parse::<u8>(),
                    parts[2].parse::<u8>(),
                )
            {
                let dark_r = r / 2;
                let dark_g = g / 2;
                let dark_b = b / 2;
                // Use lower one-quarter block (▂) with darkened foreground on same background
                let shadow_fg = format!("\x1b[38;2;{};{};{}m", dark_r, dark_g, dark_b);
                // The shadow character is at the bottom, creating a subtle border effect
                let bottom_with_shadow = format!("  {bg_code}{shadow_fg}▂▂▂▂▂▂▂{reset}");
                return (top_padding, bottom_with_shadow);
            }

            // Fallback if RGB parsing fails
            return (top_padding.clone(), top_padding);
        }
    }
    // Fallback: just return spaces for padding
    (" ".to_string(), " ".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn old_fzf_error_detection_accepts_preview_window_rejections() {
        assert!(is_old_fzf_error("invalid preview window option: wrap-word"));
        assert!(is_old_fzf_error("unknown option: --preview-window"));
        assert!(!is_old_fzf_error("some unrelated failure"));
    }

    #[test]
    fn base_fzf_command_pins_bash_for_child_commands() {
        let cmd = base_fzf_command();
        let args = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--with-shell" && pair[1] == "bash -c"),
            "fzf must not execute POSIX snippets with the user's shell: {args:?}"
        );
    }

    #[test]
    fn responsive_layout_owns_preview_placement_and_list_width() {
        let stacked = responsive_layout_for_dimensions(Some((80, 50)));
        assert_eq!(
            stacked.preview_window,
            "--preview-window=down:50%:wrap-word"
        );
        assert_eq!(stacked.list_width, 76);

        let side_by_side = responsive_layout_for_dimensions(Some((160, 40)));
        assert_eq!(
            side_by_side.preview_window,
            "--preview-window=right:50%:wrap-word"
        );
        assert_eq!(side_by_side.list_width, 76);

        let fallback = responsive_layout_for_dimensions(None);
        assert_eq!(fallback.list_width, 76);
    }

    #[test]
    fn the_package_manager_bootstrap_resolves_off_a_live_iso() {
        // The bootstrap has no profile gate and resolves the manager from the
        // detected OS, so a running Arch system without fzf can still install
        // it.
        //
        // Only the *decision* is asserted: calling the function would install
        // a package on the machine running the tests.
        let manager = crate::common::distro::OperatingSystem::detect().native_package_manager();
        assert!(
            manager.is_some(),
            "every distribution with a supported installer has a native package manager"
        );
    }

    #[test]
    fn test_try_setup_fzf_with_mise_not_activated() {
        // Ensure MISE_SHELL is not set
        let original_mise_shell = std::env::var("MISE_SHELL");
        unsafe {
            std::env::remove_var("MISE_SHELL");
        }

        // Should return false because it's not activated
        assert!(!try_setup_fzf_with_mise());

        // Restore env
        if let Ok(val) = original_mise_shell {
            unsafe {
                std::env::set_var("MISE_SHELL", val);
            }
        }
    }

    #[test]
    fn test_try_setup_fzf_with_mise_activated_and_mocked() {
        // Setup env
        let original_mise_shell = std::env::var("MISE_SHELL");
        let original_path = std::env::var("PATH").unwrap_or_default();
        unsafe {
            std::env::set_var("MISE_SHELL", "bash");
        }

        // Create a temp directory for our mock mise
        let temp_dir = tempfile::tempdir().unwrap();
        let mock_mise_path = temp_dir.path().join("mise");
        let run_marker_path = temp_dir.path().join("run_marker");

        // Write a mock script that touches run_marker and exits 0
        {
            let mut file = File::create(&mock_mise_path).unwrap();
            let script_content = format!(
                "#!/bin/sh\ntouch \"{}\"\nexit 0\n",
                run_marker_path.to_str().unwrap()
            );
            file.write_all(script_content.as_bytes()).unwrap();
        }

        // Make it executable
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&mock_mise_path, perms).unwrap();

        // Update PATH to include our temp dir
        let new_path = format!("{}:{}", temp_dir.path().to_str().unwrap(), original_path);
        unsafe {
            std::env::set_var("PATH", new_path);
        }

        // Run the setup helper
        let result = try_setup_fzf_with_mise();

        // Restore PATH and MISE_SHELL
        unsafe {
            std::env::set_var("PATH", original_path);
            if let Ok(val) = original_mise_shell {
                std::env::set_var("MISE_SHELL", val);
            } else {
                std::env::remove_var("MISE_SHELL");
            }
        }

        // Assert that the command succeeded and the script actually ran
        assert!(result);
        assert!(run_marker_path.exists());
    }
}
