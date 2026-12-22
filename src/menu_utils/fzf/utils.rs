//! Utility functions for FZF wrapper

use crossterm::terminal;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(not(test))]
use std::sync::atomic::{AtomicUsize, Ordering};

/// Set on retried processes so a failed recovery cannot restart itself forever.
const FZF_RETRY_ENV: &str = "INS_FZF_RETRY_ATTEMPTED";

/// Fallback width used when no terminal geometry is available.
const DEFAULT_PREVIEW_COLUMNS: usize = 80;

// Keep these in sync with the shared fzf theme in `theme.rs` and the
// responsive layout below. The estimate mirrors fzf's window geometry:
// horizontal margin (2% on each side for regular layouts), `--padding=1,2`
// (4 cells total horizontally) for regular layouts, `--preview-border=left`
// (border glyph + fzf's border width of 1), and the default scrollbar column
// that fzf reserves when the preview has no right border.
const PREVIEW_MARGIN_HORIZONTAL_PERCENT: usize = 2;
const PREVIEW_PADDING_HORIZONTAL: usize = 4;
const PREVIEW_BORDER_COLUMNS: usize = 2;
const PREVIEW_SCROLLBAR_COLUMNS: usize = 1;
const PREVIEW_RESERVED_COLUMNS: usize = PREVIEW_BORDER_COLUMNS + PREVIEW_SCROLLBAR_COLUMNS;
const MIN_PREVIEW_WIDTH: usize = 1 + PREVIEW_BORDER_COLUMNS;
const MIN_LIST_WIDTH: usize = 4;
const PREVIEW_SIZE_HALF: f64 = 0.5;

// Small terminals give up the decorative spacing to preserve usable content.
// The fullscreen Steam Deck terminal is comfortably above these thresholds,
// while an unmaximized 80x24 terminal is compact.
const COMPACT_MAX_COLUMNS_EXCLUSIVE: u16 = 100;
const COMPACT_MAX_ROWS_EXCLUSIVE: u16 = 30;
const REGULAR_PADDING: &str = "1,2";
const COMPACT_PADDING: &str = "0";
const STACKED_MARGIN: &str = "2%,2%";
const SIDE_MARGIN: &str = "10%,2%";
const COMPACT_MARGIN: &str = "0";

#[cfg(not(test))]
static FALLBACK_PREVIEW_COLUMNS: AtomicUsize = AtomicUsize::new(0);

/// Base fzf invocation used by every wrapper path: a plain `fzf` command with
/// `FZF_DEFAULT_OPTS` cleared so user/system-wide options cannot inject
/// unsupported flags.
pub(crate) fn base_fzf_command() -> Command {
    let mut cmd = Command::new("fzf");
    cmd.env_remove("FZF_DEFAULT_OPTS");
    // Steam shortcuts inject the game overlay into every child process. Its
    // loader warnings pollute preview panes, and the overlay is not useful for
    // fzf or its shell preview children.
    cmd.env_remove("LD_PRELOAD");
    // fzf otherwise executes previews and bindings with `$SHELL -c`, which
    // breaks our POSIX shell snippets when the user's shell is fish.
    cmd.arg("--with-shell").arg("bash -c");
    cmd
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
    /// The padding argument value (e.g., "1,2")
    pub padding: &'static str,
    /// Whether decorative outer spacing was removed for a small terminal.
    pub compact: bool,
    /// Conservative width available to list-pane content after margins and
    /// an optional side preview.
    pub list_width: usize,
    /// Estimated inner width of the preview pane, matching the
    /// `FZF_PREVIEW_COLUMNS` value fzf will export to child preview processes.
    pub preview_columns: usize,
}

fn uses_stacked_preview(cols: u16, rows: u16) -> bool {
    let ratio = cols as f32 / rows as f32;
    // Use bottom if: too narrow (<60 cols) OR aspect ratio <2:1
    cols < 60 || ratio < 2.0
}

fn is_compact_terminal(cols: u16, rows: u16) -> bool {
    cols < COMPACT_MAX_COLUMNS_EXCLUSIVE || rows < COMPACT_MAX_ROWS_EXCLUSIVE
}

fn preview_band_width(screen_columns: usize, compact: bool) -> usize {
    if compact {
        return screen_columns;
    }
    // fzf truncates percentage dimensions to int before subtracting them.
    let margin = (screen_columns as f64 * 0.01 * PREVIEW_MARGIN_HORIZONTAL_PERCENT as f64) as usize;
    screen_columns.saturating_sub(margin.saturating_mul(2) + PREVIEW_PADDING_HORIZONTAL)
}

fn layout_widths(screen_columns: usize, stacked: bool, compact: bool) -> (usize, usize) {
    let band = preview_band_width(screen_columns, compact);
    if stacked {
        let preview_columns = band.saturating_sub(PREVIEW_RESERVED_COLUMNS).max(1);
        (band, preview_columns)
    } else {
        let max_width = band.saturating_sub(MIN_LIST_WIDTH).max(MIN_PREVIEW_WIDTH);
        let width =
            ((band as f64 * PREVIEW_SIZE_HALF) as usize).clamp(MIN_PREVIEW_WIDTH, max_width);
        let preview_columns = width.saturating_sub(PREVIEW_RESERVED_COLUMNS).max(1);
        let list_width = band.saturating_sub(width);
        (list_width, preview_columns)
    }
}

fn side_preview_columns(screen_columns: usize) -> usize {
    layout_widths(screen_columns, false, false).1
}

/// Estimate the preview pane width fzf will allocate for a menu rendered in
/// the current terminal.
///
/// `responsive_layout` selects the stacked/right-half placement used by
/// [`get_responsive_layout`]; without it fzf uses its default `right:50%`.
pub(crate) fn estimated_preview_columns(
    dimensions: Option<(u16, u16)>,
    responsive_layout: bool,
) -> usize {
    if responsive_layout {
        return responsive_layout_for_dimensions(dimensions).preview_columns;
    }
    match dimensions {
        Some((cols, rows)) if cols > 0 && rows > 0 => side_preview_columns(usize::from(cols)),
        _ => DEFAULT_PREVIEW_COLUMNS,
    }
}

/// Estimate used by previews built before a menu runner can scope the exact
/// layout (for example items that pre-render their previews). Cached on real
/// terminals to keep preview construction free of repeated ioctls.
#[cfg(not(test))]
pub(crate) fn fallback_preview_columns() -> usize {
    let cached = FALLBACK_PREVIEW_COLUMNS.load(Ordering::Relaxed);
    if cached > 0 {
        return cached;
    }
    let columns = estimated_preview_columns(get_terminal_dimensions(), true);
    FALLBACK_PREVIEW_COLUMNS.store(columns, Ordering::Relaxed);
    columns
}

#[cfg(test)]
pub(crate) fn fallback_preview_columns() -> usize {
    // Content assertions should not wrap differently on narrow terminals.
    // Layout tests can request a specific width with PreviewWidthGuard.
    DEFAULT_PREVIEW_COLUMNS
}

pub(crate) fn refresh_fallback_preview_columns(dimensions: Option<(u16, u16)>) {
    #[cfg(not(test))]
    FALLBACK_PREVIEW_COLUMNS.store(
        estimated_preview_columns(dimensions, true),
        Ordering::Relaxed,
    );
    #[cfg(test)]
    let _ = dimensions;
}

/// Get the responsive layout settings based on terminal dimensions.
/// Returns appropriate preview window, margin, and padding settings:
/// - Small terminals (<100 cols or <30 rows): no outer margin or padding to
///   preserve usable content space.
/// - Narrow (<60 cols) or square-ish (aspect ratio <2:1) terminals:
///   preview at bottom, reduced vertical margins (2%) to maximize space.
/// - Wide terminals with aspect ratio >=2:1:
///   preview on right, larger vertical margins (10%) for visual balance.
/// - Falls back to bottom layout if terminal size cannot be detected.
pub(crate) fn get_responsive_layout() -> ResponsiveLayout {
    responsive_layout_for_dimensions(get_terminal_dimensions())
}

fn apply_layout_spacing_for(cmd: &mut Command, responsive_layout: bool, layout: &ResponsiveLayout) {
    if responsive_layout {
        cmd.arg(layout.preview_window);
    }
    if responsive_layout || layout.compact {
        cmd.arg("--margin").arg(layout.margin);
        cmd.arg("--padding").arg(layout.padding);
    }
}

/// Apply spacing overrides that depend on the current terminal dimensions.
/// Responsive menus also get their preview placement override here.
pub(crate) fn apply_layout_spacing(cmd: &mut Command, responsive_layout: bool) {
    let layout = get_responsive_layout();
    apply_layout_spacing_for(cmd, responsive_layout, &layout);
}

fn responsive_layout_for_dimensions(dimensions: Option<(u16, u16)>) -> ResponsiveLayout {
    if let Some((cols, rows)) = dimensions {
        let compact = is_compact_terminal(cols, rows);
        let stacked = uses_stacked_preview(cols, rows);
        let (list_width, preview_columns) = layout_widths(usize::from(cols), stacked, compact);
        let preview_window = if stacked {
            "--preview-window=down:50%:wrap-word"
        } else {
            "--preview-window=right:50%:wrap-word"
        };
        let margin = if compact {
            COMPACT_MARGIN
        } else if stacked {
            STACKED_MARGIN
        } else {
            SIDE_MARGIN
        };
        ResponsiveLayout {
            preview_window,
            margin,
            padding: if compact {
                COMPACT_PADDING
            } else {
                REGULAR_PADDING
            },
            compact,
            list_width,
            preview_columns,
        }
    } else {
        // Fallback to down if terminal size can't be detected - safer for narrow terminals
        ResponsiveLayout {
            preview_window: "--preview-window=down:50%:wrap-word",
            margin: STACKED_MARGIN,
            padding: REGULAR_PADDING,
            compact: false,
            list_width: 76,
            preview_columns: DEFAULT_PREVIEW_COLUMNS,
        }
    }
}

fn parse_fzf_version(version_output: &str) -> Option<(u32, u32, u32)> {
    let version_part = version_output.split_whitespace().next()?;
    let mut parts = version_part.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn fzf_meets_minimum_version(path: &Path) -> bool {
    let output = match Command::new(path).arg("--version").output() {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            eprintln!(
                "Warning: {} --version failed with exit status: {}",
                path.display(),
                output.status
            );
            return false;
        }
        Err(error) => {
            eprintln!("Warning: failed to run {}: {}", path.display(), error);
            return false;
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let minimum = crate::menu_utils::MIN_FZF_VERSION;
    match parse_fzf_version(&stdout) {
        Some(version) if version >= minimum => true,
        Some(version) => {
            eprintln!(
                "Warning: fzf at {} is version {}.{}.{}; requires {}.{}.{} or newer",
                path.display(),
                version.0,
                version.1,
                version.2,
                minimum.0,
                minimum.1,
                minimum.2
            );
            false
        }
        None => {
            eprintln!(
                "Warning: could not determine fzf version from {}: {}",
                path.display(),
                stdout.trim()
            );
            false
        }
    }
}

fn recovery_already_attempted() -> bool {
    std::env::var_os(FZF_RETRY_ENV).is_some()
}

fn prepend_to_path(command: &mut Command, directory: &Path) {
    let mut entries = vec![directory.to_path_buf()];
    if let Some(path) = std::env::var_os("PATH") {
        entries.extend(std::env::split_paths(&path));
    }
    match std::env::join_paths(entries) {
        Ok(path) => {
            command.env("PATH", path);
        }
        Err(error) => {
            eprintln!(
                "Warning: failed to prepend {} to PATH: {}",
                directory.display(),
                error
            );
        }
    }
}

/// Re-execute the current command, optionally making a newly installed fzf
/// directory take precedence over older binaries earlier in PATH.
fn re_execute_current_process(fzf_path: Option<&Path>) {
    eprintln!("Automatically retrying the command...\n");
    if let Ok(exe) = std::env::current_exe() {
        let mut command = std::process::Command::new(exe);
        command
            .args(std::env::args().skip(1))
            .env(FZF_RETRY_ENV, "1");
        if let Some(directory) = fzf_path.and_then(Path::parent) {
            prepend_to_path(&mut command, directory);
        }
        let child = command.spawn();
        match child {
            Ok(mut c) => {
                let status = c.wait();
                match status {
                    Ok(s) => std::process::exit(s.code().unwrap_or(0)),
                    Err(_) => std::process::exit(1),
                }
            }
            Err(error) => {
                eprintln!("Warning: failed to retry command: {}", error);
                std::process::exit(1);
            }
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
    let os = crate::common::distro::OperatingSystem::detect();
    if os.is_immutable() {
        return false;
    }
    let manager = match os.native_package_manager() {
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
        Ok(_) => match which::which("fzf") {
            Ok(path) if fzf_meets_minimum_version(&path) => {
                eprintln!("\nSuccessfully installed fzf via {manager:?}!");
                true
            }
            Ok(path) => {
                eprintln!(
                    "Warning: fzf installed via {manager:?} at {} is older than required; trying another setup method",
                    path.display()
                );
                false
            }
            Err(error) => {
                eprintln!(
                    "Warning: fzf was installed via {manager:?} but could not be found in PATH: {}",
                    error
                );
                false
            }
        },
        Err(e) => {
            eprintln!("Warning: Failed to install fzf via {manager:?}: {}", e);
            false
        }
    }
}

fn try_resolve_mise_fzf(mise_bin: &Path) -> Option<PathBuf> {
    let output = Command::new(mise_bin)
        .args(["which", "fzf"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    Some(path)
}

fn resolve_mise_fzf(mise_bin: &Path) -> Option<PathBuf> {
    let output = match Command::new(mise_bin).args(["which", "fzf"]).output() {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            eprintln!(
                "Warning: mise could not locate fzf after setup: {}",
                stderr.trim()
            );
            return None;
        }
        Err(error) => {
            eprintln!("Warning: failed to run mise which fzf: {}", error);
            return None;
        }
    };

    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    if !path.is_absolute() || !path.is_file() {
        eprintln!(
            "Warning: mise reported an invalid fzf binary path: {}",
            path.display()
        );
        return None;
    }
    Some(path)
}

fn mise_fzf_spec() -> Option<String> {
    crate::common::deps::FZF
        .packages
        .iter()
        .find(|package| package.manager() == crate::common::package::PackageManager::Mise)
        .map(|package| package.install_arg().into_owned())
}

/// Try setting up fzf using mise when it is installed.
///
/// Returns the resolved binary path when it satisfies the minimum version.
/// MISE does not need to be activated in the current shell: this is important
/// for Steam-launched processes with a minimal PATH and no MISE_SHELL.
fn try_setup_fzf_with_mise() -> Option<PathBuf> {
    let mise_bin = crate::common::package::mise_binary()?;

    if let Some(path) = try_resolve_mise_fzf(&mise_bin)
        && fzf_meets_minimum_version(&path)
    {
        return Some(path);
    }

    let spec = mise_fzf_spec()?;
    eprintln!("\nDetecting mise is installed.");
    eprintln!("Attempting to install/setup a recent version of fzf using mise...");
    eprintln!("Running: {:?} use -g {}\n", mise_bin, spec);

    let status = Command::new(&mise_bin).args(["use", "-g", &spec]).status();

    match status {
        Ok(s) if s.success() => {
            if let Some(path) = resolve_mise_fzf(&mise_bin) {
                if fzf_meets_minimum_version(&path) {
                    eprintln!("\nSuccessfully set up a recent version of fzf via mise!");
                    return Some(path);
                }
                eprintln!(
                    "Warning: mise's fzf at {} still does not meet the minimum version",
                    path.display()
                );
            }
        }
        Ok(s) => {
            eprintln!("Warning: mise failed with exit status: {}", s);
        }
        Err(e) => {
            eprintln!("Warning: Failed to execute mise: {}", e);
        }
    }
    None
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

/// Explain how to upgrade an installed fzf that rejects required options.
pub(crate) fn handle_old_fzf_error(stderr: &[u8]) {
    let stderr_str = String::from_utf8_lossy(stderr);
    if is_old_fzf_error(&stderr_str) {
        // Distro packages can lag behind the minimum. Mise users get the
        // upgrade applied automatically; everyone else gets instructions.
        if !recovery_already_attempted()
            && let Some(fzf_path) = try_setup_fzf_with_mise()
        {
            re_execute_current_process(Some(&fzf_path));
        }

        eprintln!("\n{}\n", "=".repeat(70));
        eprintln!("ERROR: Your fzf version is too old");
        eprintln!("{}\n", "=".repeat(70));
        let (major, minor, patch) = crate::menu_utils::MIN_FZF_VERSION;
        eprintln!("This program requires fzf {major}.{minor}.{patch} or newer.");
        eprintln!("Your current fzf version does not support required options.\n");
        if let Ok(path) = which::which("fzf") {
            eprintln!("Resolved fzf: {}", path.display());
            eprintln!();
        }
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
        if !recovery_already_attempted() {
            if try_setup_fzf_with_package_manager() {
                re_execute_current_process(None);
            }

            if let Some(fzf_path) = try_setup_fzf_with_mise() {
                re_execute_current_process(Some(&fzf_path));
            }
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

    fn write_executable(path: &Path, content: &str) {
        let mut file = File::create(path).unwrap();
        file.write_all(content.as_bytes()).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn old_fzf_error_detection_accepts_preview_window_rejections() {
        assert!(is_old_fzf_error("invalid preview window option: wrap-word"));
        assert!(is_old_fzf_error("unknown option: --preview-window"));
        assert!(!is_old_fzf_error("some unrelated failure"));
    }

    #[test]
    fn fzf_version_parsing_matches_the_doctor_check() {
        assert_eq!(parse_fzf_version("0.76.0 (96b2a980)"), Some((0, 76, 0)));
        assert_eq!(parse_fzf_version("0.71"), Some((0, 71, 0)));
        assert_eq!(parse_fzf_version("not-a-version"), None);
    }

    #[test]
    fn fzf_version_check_rejects_older_binaries() {
        let temp_dir = tempfile::tempdir().unwrap();
        let old_fzf = temp_dir.path().join("old-fzf");
        write_executable(&old_fzf, "#!/bin/sh\necho '0.68.0 (test)'\n");
        assert!(!fzf_meets_minimum_version(&old_fzf));

        let supported_fzf = temp_dir.path().join("supported-fzf");
        write_executable(&supported_fzf, "#!/bin/sh\necho '0.71.0 (test)'\n");
        assert!(fzf_meets_minimum_version(&supported_fzf));
    }

    #[test]
    fn retry_prepends_new_fzf_directory_before_inherited_path() {
        let mut command = Command::new("true");
        prepend_to_path(&mut command, Path::new("/opt/mise-fzf"));
        let path = command
            .get_envs()
            .find_map(|(key, value)| (key == "PATH").then(|| value.unwrap().to_owned()))
            .unwrap();
        assert_eq!(
            std::env::split_paths(&path).next().as_deref(),
            Some(Path::new("/opt/mise-fzf"))
        );
    }

    #[test]
    fn base_fzf_command_pins_bash_and_clears_steam_preload() {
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
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "LD_PRELOAD" && value.is_none()),
            "fzf and its preview shells must not inherit Steam's overlay preload"
        );
    }

    #[test]
    fn responsive_layout_owns_preview_placement_and_list_width() {
        let stacked = responsive_layout_for_dimensions(Some((100, 60)));
        assert_eq!(
            stacked.preview_window,
            "--preview-window=down:50%:wrap-word"
        );
        assert_eq!(stacked.margin, "2%,2%");
        assert_eq!(stacked.padding, "1,2");
        assert!(!stacked.compact);
        assert_eq!(stacked.list_width, 92);
        assert_eq!(stacked.preview_columns, 89);

        let side_by_side = responsive_layout_for_dimensions(Some((160, 40)));
        assert_eq!(
            side_by_side.preview_window,
            "--preview-window=right:50%:wrap-word"
        );
        assert_eq!(side_by_side.margin, "10%,2%");
        assert_eq!(side_by_side.padding, "1,2");
        assert!(!side_by_side.compact);
        assert_eq!(side_by_side.list_width, 75);
        assert_eq!(side_by_side.preview_columns, 72);

        let fallback = responsive_layout_for_dimensions(None);
        assert_eq!(fallback.list_width, 76);
        assert_eq!(fallback.preview_columns, 80);
        assert_eq!(fallback.padding, "1,2");
        assert!(!fallback.compact);
    }

    #[test]
    fn compact_terminals_drop_decorative_margins_and_padding() {
        let small_wide = responsive_layout_for_dimensions(Some((80, 24)));
        assert!(small_wide.compact);
        assert_eq!(small_wide.margin, "0");
        assert_eq!(small_wide.padding, "0");
        assert_eq!(
            small_wide.preview_window,
            "--preview-window=right:50%:wrap-word"
        );
        assert_eq!(small_wide.list_width, 40);
        assert_eq!(small_wide.preview_columns, 37);

        let small_stacked = responsive_layout_for_dimensions(Some((50, 24)));
        assert!(small_stacked.compact);
        assert_eq!(small_stacked.margin, "0");
        assert_eq!(small_stacked.padding, "0");
        assert_eq!(
            small_stacked.preview_window,
            "--preview-window=down:50%:wrap-word"
        );
        assert_eq!(small_stacked.list_width, 50);
        assert_eq!(small_stacked.preview_columns, 47);
    }

    #[test]
    fn layout_spacing_overrides_margin_and_padding_last() {
        let compact = responsive_layout_for_dimensions(Some((80, 24)));
        let mut cmd = Command::new("fzf");
        apply_layout_spacing_for(&mut cmd, true, &compact);
        let args: Vec<_> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--preview-window=right:50%:wrap-word",
                "--margin",
                "0",
                "--padding",
                "0",
            ]
        );

        let regular = responsive_layout_for_dimensions(Some((160, 40)));
        let mut cmd = Command::new("fzf");
        apply_layout_spacing_for(&mut cmd, true, &regular);
        let args: Vec<_> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--preview-window=right:50%:wrap-word",
                "--margin",
                "10%,2%",
                "--padding",
                "1,2",
            ]
        );

        let mut cmd = Command::new("fzf");
        apply_layout_spacing_for(&mut cmd, false, &regular);
        assert_eq!(cmd.get_args().count(), 0);

        let mut cmd = Command::new("fzf");
        apply_layout_spacing_for(&mut cmd, false, &compact);
        let args: Vec<_> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["--margin", "0", "--padding", "0"]);
    }

    #[test]
    fn preview_column_estimate_matches_fzf_pane_geometry() {
        // Stacked preview: full content band minus left border and scrollbar.
        assert_eq!(
            responsive_layout_for_dimensions(Some((70, 40))).preview_columns,
            67
        );
        assert_eq!(
            responsive_layout_for_dimensions(Some((50, 24))).preview_columns,
            47
        );

        // Side-by-side preview: half the band minus the same chrome.
        assert_eq!(
            responsive_layout_for_dimensions(Some((128, 30))).preview_columns,
            57
        );
        assert_eq!(estimated_preview_columns(Some((80, 24)), false), 34);
        assert_eq!(estimated_preview_columns(Some((160, 40)), false), 72);
        assert_eq!(estimated_preview_columns(None, false), 80);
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
    #[serial_test::serial]
    fn try_setup_fzf_with_mise_requires_mise() {
        let temp_dir = tempfile::tempdir().unwrap();
        let _path = crate::dot::test_util::EnvGuard::set("PATH", temp_dir.path());
        let _home = crate::dot::test_util::EnvGuard::set("HOME", temp_dir.path());
        let _shell = crate::dot::test_util::EnvGuard::set("MISE_SHELL", "bash");

        assert!(try_setup_fzf_with_mise().is_none());
    }

    #[test]
    #[serial_test::serial]
    fn try_setup_fzf_with_mise_installs_pinned_spec_without_activation() {
        let temp_dir = tempfile::tempdir().unwrap();
        let bin_dir = temp_dir.path().join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let mock_fzf_path = temp_dir.path().join("fzf");
        let installed_marker = temp_dir.path().join("installed");
        let args_log = temp_dir.path().join("args");
        write_executable(&mock_fzf_path, "#!/bin/sh\necho '0.76.0 (mock)'\n");

        let mock_mise_path = bin_dir.join("mise");
        let script_content = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"{}\"\nif [ \"$1\" = \"which\" ] && [ \"$2\" = \"fzf\" ]; then\n  if [ -f \"{}\" ]; then printf '%s\\n' \"{}\"; exit 0; fi\n  exit 1\nfi\nif [ \"$1\" = \"use\" ]; then : > \"{}\"; exit 0; fi\nexit 0\n",
            args_log.display(),
            installed_marker.display(),
            mock_fzf_path.display(),
            installed_marker.display(),
        );
        write_executable(&mock_mise_path, &script_content);

        let _path = crate::dot::test_util::EnvGuard::set("PATH", &bin_dir);
        let _home = crate::dot::test_util::EnvGuard::set("HOME", temp_dir.path());
        let _shell = crate::dot::test_util::EnvGuard::set("MISE_SHELL", "");

        let result = try_setup_fzf_with_mise();

        assert_eq!(result.as_deref(), Some(mock_fzf_path.as_path()));
        assert!(installed_marker.exists());
        let args = std::fs::read_to_string(args_log).unwrap();
        assert!(args.lines().any(|line| line == "aqua:junegunn/fzf@0.76.0"));
    }
}
