//! Shell utility functions
//!
//! This module provides common shell manipulation utilities used across the application.

use std::env;
use std::path::PathBuf;

/// Escape a string for use in a shell command
///
/// This function quotes the string only if necessary (i.e., if it contains characters
/// that have special meaning in the shell). It uses single quotes for safety.
///
/// # Examples
///
/// ```
/// use crate::common::shell::shell_quote;
///
/// assert_eq!(shell_quote("simple"), "simple");
/// assert_eq!(shell_quote("has spaces"), "'has spaces'");
/// assert_eq!(shell_quote("has'quote"), "'has'\\''quote'");
/// ```
pub fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }

    if s.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '=' | '/' | '.' | ':' | ','))
    {
        return s.to_string();
    }

    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Detect whether the current process is running from an AppImage.
pub fn is_appimage() -> bool {
    if env::var_os("APPIMAGE").is_some() {
        return true;
    }
    env::current_exe()
        .ok()
        .and_then(|path| path.to_str().map(str::to_string))
        .is_some_and(|path| path.to_lowercase().ends_with(".appimage"))
}

/// Linux appends ` (deleted)` to `/proc/self/exe` when the executing inode
/// has been unlinked or atomically replaced. The original path is still the
/// persistent binary location, so strip the marker before storing it.
#[cfg(unix)]
fn strip_deleted_executable_suffix(path: PathBuf) -> PathBuf {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    const DELETED_SUFFIX: &[u8] = b" (deleted)";
    let bytes = path.as_os_str().as_bytes();
    match bytes.strip_suffix(DELETED_SUFFIX) {
        Some(stripped) => PathBuf::from(OsString::from_vec(stripped.to_vec())),
        None => path,
    }
}

#[cfg(not(unix))]
fn strip_deleted_executable_suffix(path: PathBuf) -> PathBuf {
    path
}

/// Resolve the persistent path to the current `ins` binary.
///
/// When running from an AppImage, `std::env::current_exe()` may point into a
/// temporary FUSE mount or extraction directory. `APPIMAGE` holds the real
/// persistent AppImage path. When the binary is replaced while this process is
/// running (for example by a self-update), strip the Linux ` (deleted)` suffix.
pub fn resolve_current_binary() -> PathBuf {
    if let Some(appimage_path) = env::var_os("APPIMAGE").filter(|value| !value.is_empty()) {
        return PathBuf::from(appimage_path);
    }
    env::current_exe()
        .map(strip_deleted_executable_suffix)
        .unwrap_or_else(|_| PathBuf::from("ins"))
}

/// Get the current executable path as a shell-quoted command string.
/// Falls back to "ins" if the path cannot be determined.
pub fn current_exe_command() -> String {
    shell_quote(&resolve_current_binary().to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shell_quote() {
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("foo"), "foo");
        assert_eq!(shell_quote("foo bar"), "'foo bar'");
        assert_eq!(shell_quote("foo'bar"), "'foo'\\''bar'");
        assert_eq!(shell_quote("path/to/file"), "path/to/file");
        assert_eq!(shell_quote("--flag=value"), "--flag=value");
    }

    #[test]
    fn strips_deleted_executable_suffix() {
        assert_eq!(
            strip_deleted_executable_suffix(PathBuf::from("/home/deck/.local/bin/ins (deleted)")),
            PathBuf::from("/home/deck/.local/bin/ins")
        );
        assert_eq!(
            strip_deleted_executable_suffix(PathBuf::from("/opt/ins.AppImage (deleted)")),
            PathBuf::from("/opt/ins.AppImage")
        );
        assert_eq!(
            strip_deleted_executable_suffix(PathBuf::from("/home/deck/ins (copy)")),
            PathBuf::from("/home/deck/ins (copy)")
        );
    }
}
