use std::fs::{File, OpenOptions};

use anyhow::{Context, Result, bail};
use nix::fcntl::{Flock, FlockArg};

use crate::assist::deps::{WL_CLIPBOARD, XCLIP};
use crate::common::package::InstallResult;
use crate::common::systemd::{
    SystemdManager, ensure_graphical_session_target, import_display_environment,
};
use crate::settings::deps::CLIPHIST;

use super::history::ClipBackend;

const SERVICE: &str = "ins-clip";
const SERVICE_DESCRIPTION: &str = "Clipboard history capture (instantCLI)";
const LEGACY_X11_SERVICE: &str = "ins-clip-x11";
const LEGACY_CLIPHIST_SERVICE: &str = "cliphist";
/// Former X11 backend. Text-only and ordered before DISPLAY is available.
const LEGACY_CLIPMENU_SERVICE: &str = "clipmenud";
const LEGACY_SERVICES: [&str; 3] = [
    LEGACY_CLIPMENU_SERVICE,
    LEGACY_CLIPHIST_SERVICE,
    LEGACY_X11_SERVICE,
];

/// Other clipboard managers that fight over selection ownership or record
/// duplicate history. Matched against `/proc/<pid>/comm`.
const CONFLICTING_MANAGERS: &[&str] = &[
    "clipmenud",
    "clipcatd",
    "greenclip",
    "copyq",
    "parcellite",
    "clipit",
    "diodon",
    "xfce4-clipman",
    "gpaste-daemon",
];

#[derive(Debug, Clone)]
pub struct ClipServiceStatus {
    pub backend: ClipBackend,
    pub installed: bool,
    pub enabled: bool,
    pub active: bool,
    /// A per-backend capture service from an earlier version is still running.
    pub legacy_active: bool,
    pub conflicts: Vec<String>,
}

fn dependencies_installed(backend: ClipBackend) -> bool {
    CLIPHIST.is_installed()
        && match backend {
            ClipBackend::X11 => XCLIP.is_installed(),
            ClipBackend::Wayland => WL_CLIPBOARD.is_installed(),
        }
}

pub fn status(backend: ClipBackend) -> ClipServiceStatus {
    let installed = dependencies_installed(backend);
    let systemd = SystemdManager::user();
    let active = installed && systemd.is_active(SERVICE);
    ClipServiceStatus {
        backend,
        installed,
        enabled: installed && systemd.is_enabled(SERVICE),
        active,
        // Only worth asking when the current service is not already running.
        legacy_active: !active && LEGACY_SERVICES.iter().any(|name| systemd.is_active(name)),
        conflicts: running_conflicts(),
    }
}

/// Install dependencies and start capture. Returns `false` when the user
/// cancelled the installation.
///
/// The unit dispatches to the X11 or Wayland capture loop at start, so a single
/// enable covers both session types. Legacy units are kept for rollback until
/// the replacement reports readiness.
pub fn enable(backend: ClipBackend) -> Result<bool> {
    if !ensure_installed(&CLIPHIST)? {
        return Ok(false);
    }
    let capture_dependency = match backend {
        ClipBackend::X11 => &XCLIP,
        ClipBackend::Wayland => &WL_CLIPBOARD,
    };
    if !ensure_installed(capture_dependency)? {
        return Ok(false);
    }

    let _lock = service_lock()?;
    let systemd = SystemdManager::user();

    // The manager starts the unit with its own environment, not this shell's.
    // Import the session before systemd evaluates the unit.
    let environment_changed = import_display_environment()?;
    let unit_changed = write_unit(&systemd)?;

    // The unit is bound to graphical-session.target, which lightweight window
    // managers do not always activate themselves.
    if !systemd.is_active("graphical-session.target") {
        ensure_graphical_session_target()?;
    }

    migrate(&systemd, unit_changed || environment_changed)?;
    Ok(true)
}

fn migrate(systemd: &SystemdManager, restart: bool) -> Result<()> {
    let mut stopped = Vec::new();
    let mut starting_replacement = false;
    let migration = (|| {
        for service in LEGACY_SERVICES {
            if systemd.is_active(service) {
                stopped.push(service);
                systemd.stop(service)?;
            }
        }

        starting_replacement = true;
        start_capture(systemd, restart)?;
        if !systemd.is_enabled(SERVICE) {
            systemd.enable(SERVICE)?;
        }
        Ok(())
    })();

    if let Err(error) = migration {
        let mut rollback_errors = Vec::new();
        if starting_replacement && let Err(error) = systemd.stop(SERVICE) {
            rollback_errors.push(error.to_string());
        }
        for service in stopped {
            if let Err(error) = systemd.start(service) {
                rollback_errors.push(error.to_string());
            }
        }
        if !rollback_errors.is_empty() {
            return Err(error).with_context(|| {
                format!(
                    "Clipboard capture migration rollback failed ({})",
                    rollback_errors.join(", ")
                )
            });
        }
        return Err(error);
    }

    remove_legacy_services(systemd)
}

fn start_capture(systemd: &SystemdManager, restart: bool) -> Result<()> {
    if !systemd.is_active(SERVICE) {
        // A start limit left behind by an earlier login must not block this start.
        let _ = systemd.reset_failed(SERVICE);
        systemd.start(SERVICE)?;
    } else if restart {
        systemd.restart(SERVICE)?;
    }
    if !systemd.is_active(SERVICE) {
        bail!(
            "{SERVICE}.service did not become ready. Check `systemctl --user status {SERVICE}.service` +             or run `ins doctor run session-environment`."
        );
    }
    Ok(())
}

pub(crate) fn resume_for_session(environment_changed: bool) -> Result<()> {
    let systemd = SystemdManager::user();
    if systemd.is_enabled(SERVICE) {
        let _lock = service_lock()?;
        if systemd.is_enabled(SERVICE) {
            start_capture(&systemd, environment_changed)?;
        }
    }
    Ok(())
}

/// Stop capture in every session type, including services from older versions.
pub fn disable() -> Result<()> {
    let _lock = service_lock()?;
    let systemd = SystemdManager::user();
    for service in [SERVICE].into_iter().chain(LEGACY_SERVICES) {
        disable_if_present(&systemd, service)?;
    }
    Ok(())
}

fn ensure_installed(dependency: &'static crate::common::package::Dependency) -> Result<bool> {
    Ok(matches!(
        dependency.ensure()?.result,
        InstallResult::Installed | InstallResult::AlreadyInstalled
    ))
}

fn disable_if_present(systemd: &SystemdManager, service: &str) -> Result<()> {
    if systemd.is_enabled(service) || systemd.is_active(service) {
        systemd.disable_and_stop(service)?;
    }
    Ok(())
}

fn remove_legacy_services(systemd: &SystemdManager) -> Result<()> {
    for service in LEGACY_SERVICES {
        disable_if_present(systemd, service)?;
    }

    // The X11 unit and the Wayland condition drop-in were generated by earlier
    // versions; leave no stale files behind.
    systemd.remove_user_service_file(LEGACY_X11_SERVICE)?;
    if remove_wayland_condition_dropin()? {
        systemd.daemon_reload()?;
    }
    Ok(())
}

/// Remove the drop-in earlier versions added to the packaged cliphist unit.
fn remove_wayland_condition_dropin() -> Result<bool> {
    let dir = user_unit_dir()?.join(format!("{LEGACY_CLIPHIST_SERVICE}.service.d"));
    let path = dir.join("ins-wayland-only.conf");
    match std::fs::remove_file(&path) {
        Ok(()) => {
            let _ = std::fs::remove_dir(&dir);
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("Failed to remove {}", path.display())),
    }
}

fn user_unit_dir() -> Result<std::path::PathBuf> {
    Ok(dirs::config_dir()
        .context("unable to determine user config directory")?
        .join("systemd/user"))
}

fn service_lock() -> Result<Flock<File>> {
    let dir = crate::common::paths::instant_config_dir()?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("clip-service.lock"))
        .context("Failed to open the clipboard service lock")?;
    Flock::lock(file, FlockArg::LockExclusive)
        .map_err(|(_, error)| error)
        .context("Failed to lock the clipboard service")
}

/// Write the capture unit. Returns whether the file content changed.
fn write_unit(systemd: &SystemdManager) -> Result<bool> {
    let executable = std::env::current_exe().context("Failed to locate the ins executable")?;
    let content = unit_content(&executable.to_string_lossy());
    let path = user_unit_dir()?.join(format!("{SERVICE}.service"));
    if std::fs::read_to_string(&path).is_ok_and(|existing| existing == content) {
        return Ok(false);
    }
    systemd.create_user_service_file(SERVICE, &content)?;
    Ok(true)
}

fn unit_content(executable: &str) -> String {
    format!(
        "[Unit]\n\
         Description={SERVICE_DESCRIPTION}\n\
         PartOf=graphical-session.target\n\
         After=graphical-session.target\n\
         Requisite=graphical-session.target\n\
         StartLimitIntervalSec=120\n\
         StartLimitBurst=20\n\
         \n\
         [Service]\n\
         Type=notify\n\
         NotifyAccess=all\n\
         RuntimeDirectory=ins-clip\n\
         TimeoutStartSec=15\n\
         ExecStart=\"{executable}\" clip watch\n\
         Restart=on-failure\n\
         RestartSec=3\n\
         \n\
         [Install]\n\
         WantedBy=graphical-session.target\n"
    )
}

fn running_conflicts() -> Vec<String> {
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut found: Vec<String> = processes
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("comm")).ok())
        .map(|comm| comm.trim().to_string())
        .filter(|comm| CONFLICTING_MANAGERS.contains(&comm.as_str()))
        .collect();
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_runs_the_single_dispatcher() {
        let unit = unit_content("/usr/bin/ins");
        assert!(unit.contains("ExecStart=\"/usr/bin/ins\" clip watch"));
        assert!(unit.contains("PartOf=graphical-session.target"));
        assert!(unit.contains("WantedBy=graphical-session.target"));
        assert!(unit.contains("Type=notify"));
        assert!(unit.contains("NotifyAccess=all"));
        // Session selection happens at runtime, not through a start condition.
        assert!(!unit.contains("ConditionEnvironment"));
        assert!(unit.contains("StartLimitBurst=20"));
    }
}
