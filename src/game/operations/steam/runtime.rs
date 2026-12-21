use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};

static EXPLICIT_LAUNCHED_FROM_STEAM: AtomicBool = AtomicBool::new(false);

/// Record that this process was started through an ins-created Steam shortcut.
pub fn mark_launched_from_steam() {
    EXPLICIT_LAUNCHED_FROM_STEAM.store(true, Ordering::Relaxed);
}

pub(crate) fn is_steam_running() -> bool {
    Command::new("pgrep")
        .arg("-x")
        .arg("steam")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn env_value(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn game_mode_from_env(get: impl Fn(&str) -> Option<String>) -> bool {
    if get("GAMESCOPE_WAYLAND_DISPLAY").is_some() {
        return true;
    }
    if get("XDG_SESSION_DESKTOP").is_some_and(|value| value.eq_ignore_ascii_case("gamescope")) {
        return true;
    }
    get("XDG_CURRENT_DESKTOP").is_some_and(|value| {
        value
            .split(':')
            .any(|desktop| desktop.eq_ignore_ascii_case("gamescope"))
    })
}

pub fn is_game_mode() -> bool {
    game_mode_from_env(env_value)
}

fn env_indicates_steam_launch(get: impl Fn(&str) -> Option<String>) -> bool {
    for key in ["SteamGameId", "SteamAppId", "SteamEnv"] {
        if get(key).is_some_and(|value| value != "0") {
            return true;
        }
    }
    get("LD_PRELOAD").is_some_and(|value| value.contains("gameoverlayrenderer"))
}

pub fn launched_from_steam() -> bool {
    EXPLICIT_LAUNCHED_FROM_STEAM.load(Ordering::Relaxed) || env_indicates_steam_launch(env_value)
}

fn steam_ids_from_environ(bytes: &[u8]) -> HashSet<String> {
    bytes
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let text = std::str::from_utf8(entry).ok()?;
            let (key, value) = text.split_once('=')?;
            if matches!(key, "SteamGameId" | "SteamAppId" | "STEAM_COMPAT_APP_ID")
                && !value.is_empty()
                && value != "0"
            {
                Some(value.to_string())
            } else {
                None
            }
        })
        .collect()
}

fn self_steam_ids() -> HashSet<String> {
    std::env::vars()
        .filter_map(|(key, value)| {
            (matches!(
                key.as_str(),
                "SteamGameId" | "SteamAppId" | "STEAM_COMPAT_APP_ID"
            ) && !value.is_empty()
                && value != "0")
                .then_some(value)
        })
        .collect()
}

fn has_other_steam_game(proc_root: &Path, self_ids: &HashSet<String>) -> Result<bool> {
    let entries = std::fs::read_dir(proc_root)
        .with_context(|| format!("Failed to inspect {}", proc_root.display()))?;
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !name.chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if name.parse::<u32>().ok() == Some(std::process::id()) {
            continue;
        }
        let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        let ids = steam_ids_from_environ(&environ);
        if ids.iter().any(|id| !self_ids.contains(id)) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileWriteBlocker {
    GameMode,
    LaunchedFromSteam,
    ActiveGame,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileWriteAccess {
    Ready,
    NeedsRestart,
    Blocked(FileWriteBlocker),
}

fn classify_file_write_access(
    steam_running: bool,
    game_mode: bool,
    launched_from_steam: bool,
    active_game: Result<bool, ()>,
) -> FileWriteAccess {
    if !steam_running {
        return FileWriteAccess::Ready;
    }
    if game_mode {
        return FileWriteAccess::Blocked(FileWriteBlocker::GameMode);
    }
    if launched_from_steam {
        return FileWriteAccess::Blocked(FileWriteBlocker::LaunchedFromSteam);
    }
    match active_game {
        Ok(false) => FileWriteAccess::NeedsRestart,
        Ok(true) => FileWriteAccess::Blocked(FileWriteBlocker::ActiveGame),
        Err(()) => FileWriteAccess::Blocked(FileWriteBlocker::Unknown),
    }
}

/// Determine whether changing Steam shortcuts/collections is currently safe.
///
/// Direct file edits are only made when Steam is either closed or can be
/// restarted safely from Desktop Mode. Game Mode and Steam-launched processes
/// are always refused.
pub fn file_write_access() -> FileWriteAccess {
    if !is_steam_running() {
        return FileWriteAccess::Ready;
    }
    let active_game = has_other_steam_game(Path::new("/proc"), &self_steam_ids()).map_err(|_| ());
    classify_file_write_access(true, is_game_mode(), launched_from_steam(), active_game)
}

#[derive(Debug, Clone)]
enum SteamLauncher {
    Native(PathBuf),
    Flatpak(PathBuf),
}

impl SteamLauncher {
    fn detect() -> Option<Self> {
        if let Ok(path) = which::which("steam") {
            return Some(Self::Native(path));
        }
        let flatpak = which::which("flatpak").ok()?;
        let installed = Command::new(&flatpak)
            .args(["info", "com.valvesoftware.Steam"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        installed.then_some(Self::Flatpak(flatpak))
    }

    fn shutdown_command(&self) -> Command {
        match self {
            Self::Native(path) => {
                let mut command = Command::new(path);
                command.arg("-shutdown");
                command
            }
            Self::Flatpak(path) => {
                let mut command = Command::new(path);
                command.args(["run", "com.valvesoftware.Steam", "-shutdown"]);
                command
            }
        }
    }

    fn start_command(&self) -> Command {
        match self {
            Self::Native(path) => Command::new(path),
            Self::Flatpak(path) => {
                let mut command = Command::new(path);
                command.args(["run", "com.valvesoftware.Steam"]);
                command
            }
        }
    }
}

fn wait_until(timeout: Duration, interval: Duration, mut check: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if check() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(interval.min(deadline.saturating_duration_since(Instant::now())));
    }
}

/// A Steam process that was gracefully stopped so files can be updated.
pub struct DesktopSteamRestart {
    launcher: SteamLauncher,
}

impl DesktopSteamRestart {
    /// Gracefully close Steam and wait for it to exit. Never force-kills Steam.
    pub fn close_for_update() -> Result<Self> {
        let launcher = SteamLauncher::detect().ok_or_else(|| {
            anyhow!(
                "Could not find a Steam launcher (native steam command or Flatpak com.valvesoftware.Steam)."
            )
        })?;
        let status = launcher
            .shutdown_command()
            .status()
            .context("Failed to request Steam to shut down")?;
        if !status.success() {
            bail!(
                "Steam's shutdown command exited with status {:?}. No changes were made.",
                status.code()
            );
        }
        if !wait_until(Duration::from_secs(20), Duration::from_millis(200), || {
            !is_steam_running()
        }) {
            bail!("Steam did not shut down within 20 seconds. No changes were made.");
        }
        Ok(Self { launcher })
    }

    /// Start Steam again after a successful or failed update attempt.
    pub fn reopen(self) -> Result<()> {
        let mut command = self.launcher.start_command();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Failed to start Steam again")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_game_mode_from_gamescope_signals() {
        assert!(game_mode_from_env(|key| match key {
            "XDG_CURRENT_DESKTOP" => Some("gamescope".to_string()),
            _ => None,
        }));
        assert!(game_mode_from_env(|key| match key {
            "XDG_SESSION_DESKTOP" => Some("gamescope".to_string()),
            _ => None,
        }));
        assert!(game_mode_from_env(|key| match key {
            "GAMESCOPE_WAYLAND_DISPLAY" => Some("wayland-1".to_string()),
            _ => None,
        }));
        assert!(!game_mode_from_env(|key| match key {
            "XDG_CURRENT_DESKTOP" => Some("KDE".to_string()),
            "XDG_SESSION_DESKTOP" => Some("KDE".to_string()),
            _ => None,
        }));
    }

    #[test]
    fn detects_steam_launch_environment() {
        assert!(env_indicates_steam_launch(|key| match key {
            "SteamGameId" => Some("123".to_string()),
            _ => None,
        }));
        assert!(env_indicates_steam_launch(|key| match key {
            "LD_PRELOAD" => Some("/tmp/gameoverlayrenderer.so".to_string()),
            _ => None,
        }));
        assert!(!env_indicates_steam_launch(|key| match key {
            "SteamAppId" => Some("0".to_string()),
            _ => None,
        }));
    }

    #[test]
    fn classifies_file_write_access() {
        assert_eq!(
            classify_file_write_access(false, true, true, Ok(true)),
            FileWriteAccess::Ready
        );
        assert_eq!(
            classify_file_write_access(true, true, false, Ok(false)),
            FileWriteAccess::Blocked(FileWriteBlocker::GameMode)
        );
        assert_eq!(
            classify_file_write_access(true, false, true, Ok(false)),
            FileWriteAccess::Blocked(FileWriteBlocker::LaunchedFromSteam)
        );
        assert_eq!(
            classify_file_write_access(true, false, false, Ok(true)),
            FileWriteAccess::Blocked(FileWriteBlocker::ActiveGame)
        );
        assert_eq!(
            classify_file_write_access(true, false, false, Err(())),
            FileWriteAccess::Blocked(FileWriteBlocker::Unknown)
        );
        assert_eq!(
            classify_file_write_access(true, false, false, Ok(false)),
            FileWriteAccess::NeedsRestart
        );
    }

    #[test]
    fn process_scan_excludes_current_shortcut_ids() {
        let temp = tempfile::tempdir().unwrap();
        let proc_root = temp.path();
        let first = proc_root.join("100");
        let second = proc_root.join("200");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(
            first.join("environ"),
            b"PATH=/usr/bin\0SteamGameId=111\0SteamAppId=222\0",
        )
        .unwrap();
        std::fs::write(second.join("environ"), b"PATH=/usr/bin\0HOME=/home/deck\0").unwrap();

        let self_ids: HashSet<String> = ["111".to_string(), "222".to_string()].into();
        assert!(!has_other_steam_game(proc_root, &self_ids).unwrap());

        let other_ids: HashSet<String> = ["111".to_string(), "222".to_string()].into();
        std::fs::write(second.join("environ"), b"SteamGameId=333\0").unwrap();
        assert!(has_other_steam_game(proc_root, &other_ids).unwrap());
    }

    #[test]
    fn wait_until_polls_until_condition_holds() {
        let mut attempts = 0;
        assert!(wait_until(
            Duration::from_secs(1),
            Duration::from_millis(1),
            || {
                attempts += 1;
                attempts >= 2
            }
        ));
        assert!(!wait_until(
            Duration::from_millis(5),
            Duration::from_millis(1),
            || false
        ));
    }

    #[test]
    #[serial_test::serial]
    fn desktop_restart_gracefully_closes_and_reopens_steam() {
        use crate::dot::test_util::EnvGuard;
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let bin = temp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let running_marker = temp.path().join("steam-running");
        let started_marker = temp.path().join("steam-started");
        std::fs::write(&running_marker, "").unwrap();

        let pgrep = bin.join("pgrep");
        std::fs::write(
            &pgrep,
            format!(
                "#!/bin/sh\nif [ -f {} ]; then exit 0; else exit 1; fi\n",
                crate::common::shell::shell_quote(&running_marker.to_string_lossy())
            ),
        )
        .unwrap();
        let steam = bin.join("steam");
        std::fs::write(
            &steam,
            format!(
                "#!/bin/sh\nif [ \"$1\" = \"-shutdown\" ]; then rm -f {}; exit 0; fi\ntouch {}\nexit 0\n",
                crate::common::shell::shell_quote(&running_marker.to_string_lossy()),
                crate::common::shell::shell_quote(&started_marker.to_string_lossy()),
            ),
        )
        .unwrap();
        for path in [&pgrep, &steam] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        let _path = EnvGuard::set("PATH", std::env::join_paths(paths).unwrap());

        let restart = DesktopSteamRestart::close_for_update().unwrap();
        assert!(!running_marker.exists());
        restart.reopen().unwrap();
        assert!(wait_until(
            Duration::from_secs(1),
            Duration::from_millis(10),
            || started_marker.exists()
        ));
    }
}
