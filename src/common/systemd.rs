use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::common::display_server::DisplayServer;

const GRAPHICAL_SESSION_ANCHOR: &str = "ins-graphical-session.service";

/// Ensure the standard graphical user-session target is active.
/// `graphical-session.target` has `RefuseManualStart=yes`, so compositors are
/// expected to pull it in through a session-specific unit. Use a transient
/// anchor as a compatibility bridge for lightweight compositors that do not
/// provide one. The anchor naturally disappears with the user manager.
pub fn ensure_graphical_session_target() -> Result<()> {
    let systemd = SystemdManager::user();
    if systemd.is_active("graphical-session.target") {
        return Ok(());
    }

    let output = Command::new("systemd-run")
        .args([
            "--user",
            &format!("--unit={GRAPHICAL_SESSION_ANCHOR}"),
            "--property=Type=oneshot",
            "--property=RemainAfterExit=yes",
            "--property=Wants=graphical-session.target",
            "--property=Before=graphical-session.target",
            "/usr/bin/true",
        ])
        .output()
        .context("Failed to activate the graphical user session")?;
    anyhow::ensure!(
        output.status.success(),
        "Failed to activate the graphical user session: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    anyhow::ensure!(
        systemd.is_active("graphical-session.target"),
        "graphical-session.target did not become active"
    );
    Ok(())
}

const DISPLAY_VARIABLES: &[&str] = &[
    "WAYLAND_DISPLAY",
    "WAYLAND_SOCKET",
    "DISPLAY",
    "XAUTHORITY",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
];

pub(crate) type DisplayEnvironment = HashMap<&'static str, OsString>;

/// The environment to export from a local graphical session. SSH sessions
/// with X11 forwarding must not replace the desktop's display in the manager.
pub(crate) fn current_display_environment() -> Option<DisplayEnvironment> {
    let backend = DisplayServer::detect_reachable();
    if backend.is_unknown() || (backend.is_x11() && std::env::var_os("SSH_CONNECTION").is_some()) {
        return None;
    }

    let mut vars = DisplayEnvironment::new();
    for &name in DISPLAY_VARIABLES {
        let value = match name {
            // The file descriptor belongs to this process.
            "WAYLAND_SOCKET" => None,
            "WAYLAND_DISPLAY" if backend.is_x11() => None,
            "XDG_SESSION_TYPE" => Some(
                if backend.is_wayland() {
                    "wayland"
                } else {
                    "x11"
                }
                .into(),
            ),
            _ => std::env::var_os(name).filter(|value| !value.is_empty()),
        };
        if let Some(value) = value {
            vars.insert(name, value);
        }
    }
    Some(vars)
}

pub(crate) fn manager_display_environment(systemctl: &Path) -> Result<DisplayEnvironment> {
    let output = Command::new(systemctl)
        .args(["--user", "show-environment"])
        .output()
        .context("Failed to read the systemd user environment")?;
    ensure!(output.status.success(), "systemctl show-environment failed");
    Ok(parse_display_environment(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

fn parse_display_environment(output: &str) -> DisplayEnvironment {
    DISPLAY_VARIABLES
        .iter()
        .filter_map(|&name| {
            let value = output.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key == name).then_some(value)
            })?;
            let words = shell_words::split(value).ok()?;
            Some((name, words.join(" ").into()))
        })
        .collect()
}

pub(crate) fn changed_display_variables(
    manager: &DisplayEnvironment,
    session: &DisplayEnvironment,
) -> Vec<&'static str> {
    DISPLAY_VARIABLES
        .iter()
        .copied()
        .filter(|name| manager.get(name) != session.get(name))
        .collect()
}

pub(crate) fn sync_display_environment(
    systemctl: &Path,
    manager: &DisplayEnvironment,
    session: &DisplayEnvironment,
) -> Result<bool> {
    let mut set = Vec::new();
    let mut unset = Vec::new();
    for name in changed_display_variables(manager, session) {
        if let Some(value) = session.get(name) {
            let mut assignment = OsString::from(format!("{name}="));
            assignment.push(value);
            set.push(assignment);
        } else {
            unset.push(name);
        }
    }

    if !set.is_empty() {
        let status = Command::new(systemctl)
            .args(["--user", "set-environment"])
            .args(&set)
            .status()
            .context("Updating the systemd user environment")?;
        ensure!(
            status.success(),
            "Could not set the graphical session variables in systemd"
        );
    }
    if !unset.is_empty() {
        let status = Command::new(systemctl)
            .args(["--user", "unset-environment"])
            .args(&unset)
            .status()
            .context("Clearing stale variables from the systemd user environment")?;
        ensure!(
            status.success(),
            "Could not unset stale graphical session variables in systemd"
        );
    }
    Ok(!set.is_empty() || !unset.is_empty())
}

pub(crate) fn import_display_environment() -> Result<bool> {
    import_display_environment_with(Path::new("systemctl"))
}

pub(crate) fn import_display_environment_with(systemctl: &Path) -> Result<bool> {
    let Some(session) = current_display_environment() else {
        return Ok(false);
    };
    sync_display_environment(
        systemctl,
        &manager_display_environment(systemctl)?,
        &session,
    )
}

/// Represents the scope of a systemd service (system or user)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum ServiceScope {
    System,
    User,
}

impl ServiceScope {
    /// Canonical lowercase name used in CLI args, preview keys, and payloads.
    pub fn as_str(&self) -> &'static str {
        match self {
            ServiceScope::System => "system",
            ServiceScope::User => "user",
        }
    }

    pub fn systemctl_args(&self) -> Vec<&'static str> {
        match self {
            ServiceScope::System => vec![],
            ServiceScope::User => vec!["--user"],
        }
    }
}

/// Configuration for creating a user service
#[derive(Debug, Clone)]
pub struct UserServiceConfig {
    pub name: String,
    pub description: String,
    pub exec_start: String,
}

impl UserServiceConfig {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        exec_start: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            exec_start: exec_start.into(),
        }
    }

    /// Generate the service file content
    pub fn to_service_content(&self) -> String {
        format!(
            "[Unit]\nDescription={}\n\n[Service]\nExecStart={}\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n",
            self.description, self.exec_start
        )
    }
}

/// Systemd service manager for common operations
pub struct SystemdManager {
    scope: ServiceScope,
    use_sudo: bool,
}

impl SystemdManager {
    pub fn new(scope: ServiceScope) -> Self {
        Self {
            scope,
            use_sudo: false,
        }
    }

    pub fn new_with_sudo(scope: ServiceScope) -> Self {
        Self {
            scope,
            use_sudo: true,
        }
    }

    pub fn system() -> Self {
        Self::new(ServiceScope::System)
    }

    pub fn system_with_sudo() -> Self {
        Self::new_with_sudo(ServiceScope::System)
    }

    pub fn user() -> Self {
        Self::new(ServiceScope::User)
    }

    pub fn is_active(&self, service_name: &str) -> bool {
        self.run_systemctl(&["is-active", "--quiet", service_name])
            .map(|status| status.success())
            .unwrap_or(false)
    }

    pub fn is_enabled(&self, service_name: &str) -> bool {
        self.run_systemctl(&["is-enabled", "--quiet", service_name])
            .map(|status| status.success())
            .unwrap_or(false)
    }

    pub fn service_exists(&self, service_name: &str) -> bool {
        self.run_systemctl_output(&["list-unit-files"])
            .map(|output| {
                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    stdout.lines().any(|line| line.starts_with(service_name))
                } else {
                    false
                }
            })
            .unwrap_or(false)
    }

    /// Start a service
    pub fn start(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["start", service_name])
            .with_context(|| format!("Failed to start service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to start service '{}'", service_name);
        }
        Ok(())
    }

    /// Stop a service
    pub fn stop(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["stop", service_name])
            .with_context(|| format!("Failed to stop service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to stop service '{}'", service_name);
        }
        Ok(())
    }

    /// Restart a service
    pub fn restart(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["restart", service_name])
            .with_context(|| format!("Failed to restart service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to restart service '{}'", service_name);
        }
        Ok(())
    }

    /// Enable a service
    pub fn enable(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["enable", service_name])
            .with_context(|| format!("Failed to enable service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to enable service '{}'", service_name);
        }
        Ok(())
    }

    /// Disable a service
    pub fn disable(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["disable", service_name])
            .with_context(|| format!("Failed to disable service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to disable service '{}'", service_name);
        }
        Ok(())
    }

    /// Enable and start a service
    pub fn enable_and_start(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["enable", "--now", service_name])
            .with_context(|| format!("Failed to enable and start service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to enable and start service '{}'", service_name);
        }
        Ok(())
    }

    /// Disable and stop a service
    pub fn disable_and_stop(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["disable", "--now", service_name])
            .with_context(|| format!("Failed to disable and stop service '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to disable and stop service '{}'", service_name);
        }
        Ok(())
    }

    /// Clear a failed or start-limit state so a later start can succeed.
    pub fn reset_failed(&self, service_name: &str) -> Result<()> {
        let status = self
            .run_systemctl(&["reset-failed", service_name])
            .with_context(|| format!("Failed to reset failed state of '{}'", service_name))?;

        if !status.success() {
            anyhow::bail!("Failed to reset failed state of '{}'", service_name);
        }
        Ok(())
    }

    /// Remove a generated user unit file. Missing files are not an error.
    pub fn remove_user_service_file(&self, service_name: &str) -> Result<()> {
        if self.scope != ServiceScope::User {
            anyhow::bail!("remove_user_service_file can only be used with user scope");
        }

        let path = self
            .get_user_service_dir()?
            .join(format!("{}.service", service_name));
        match std::fs::remove_file(&path) {
            Ok(()) => {
                self.daemon_reload()?;
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error)
                .with_context(|| format!("Failed to remove service file {}", path.display())),
        }
    }

    /// Reload systemd daemon
    pub fn daemon_reload(&self) -> Result<()> {
        let status = self
            .run_systemctl(&["daemon-reload"])
            .context("Failed to reload systemd daemon")?;

        if !status.success() {
            anyhow::bail!("Failed to reload systemd daemon");
        }
        Ok(())
    }

    pub fn create_user_service(&self, config: &UserServiceConfig) -> Result<()> {
        if self.scope != ServiceScope::User {
            anyhow::bail!("create_user_service can only be used with user scope");
        }

        let service_dir = self.get_user_service_dir()?;
        std::fs::create_dir_all(&service_dir).with_context(|| {
            format!(
                "Failed to create service directory {}",
                service_dir.display()
            )
        })?;

        let service_path = service_dir.join(format!("{}.service", config.name));
        let service_content = config.to_service_content();

        std::fs::write(&service_path, service_content)
            .with_context(|| format!("Failed to write service file {}", service_path.display()))?;

        // Reload daemon to pick up the new service file
        self.daemon_reload()?;

        Ok(())
    }

    pub fn create_user_service_file(
        &self,
        service_name: &str,
        service_content: &str,
    ) -> Result<()> {
        if self.scope != ServiceScope::User {
            anyhow::bail!("create_user_service_file can only be used with user scope");
        }

        let service_dir = self.get_user_service_dir()?;
        std::fs::create_dir_all(&service_dir).with_context(|| {
            format!(
                "Failed to create service directory {}",
                service_dir.display()
            )
        })?;

        let service_path = service_dir.join(format!("{}.service", service_name));
        std::fs::write(&service_path, service_content)
            .with_context(|| format!("Failed to write service file {}", service_path.display()))?;

        // Reload daemon to pick up the new service file
        self.daemon_reload()?;

        Ok(())
    }

    fn get_user_service_dir(&self) -> Result<std::path::PathBuf> {
        let config_dir = dirs::config_dir().context("unable to determine user config directory")?;
        Ok(config_dir.join("systemd").join("user"))
    }

    /// Run systemctl with the appropriate scope arguments
    fn run_systemctl(&self, args: &[&str]) -> Result<std::process::ExitStatus> {
        let mut full_args = self.scope.systemctl_args();
        full_args.extend_from_slice(args);

        let mut cmd = if self.use_sudo {
            let mut cmd = Command::new("/usr/bin/sudo");
            cmd.arg("systemctl");
            cmd.args(&full_args);
            cmd
        } else {
            let mut cmd = Command::new("systemctl");
            cmd.args(&full_args);
            cmd
        };

        let status = cmd
            .status()
            .with_context(|| format!("Failed to run systemctl with args: {:?}", full_args))?;
        Ok(status)
    }

    /// Run systemctl with the appropriate scope arguments and return output
    fn run_systemctl_output(&self, args: &[&str]) -> Result<std::process::Output> {
        let mut full_args = self.scope.systemctl_args();
        full_args.extend_from_slice(args);

        let mut cmd = if self.use_sudo {
            let mut cmd = Command::new("/usr/bin/sudo");
            cmd.arg("systemctl");
            cmd.args(&full_args);
            cmd
        } else {
            let mut cmd = Command::new("systemctl");
            cmd.args(&full_args);
            cmd
        };

        let output = cmd
            .output()
            .with_context(|| format!("Failed to run systemctl with args: {:?}", full_args))?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_service_scope_args() {
        assert_eq!(
            ServiceScope::System.systemctl_args(),
            vec![] as Vec<&'static str>
        );
        assert_eq!(ServiceScope::User.systemctl_args(), vec!["--user"]);
    }

    #[test]
    fn test_user_service_config() {
        let config = UserServiceConfig::new("test-service", "Test Service", "/usr/bin/test");
        let content = config.to_service_content();

        assert!(content.contains("Description=Test Service"));
        assert!(content.contains("ExecStart=/usr/bin/test"));
        assert!(content.contains("Restart=always"));
        assert!(content.contains("RestartSec=5"));
        assert!(content.contains("WantedBy=default.target"));
    }

    #[test]
    fn reads_quoted_values_and_detects_added_changed_and_removed_variables() {
        let manager = parse_display_environment(
            "DISPLAY=:0\nXAUTHORITY='/home/user with spaces/.Xauthority'\nWAYLAND_DISPLAY=wayland-0\nPATH=/bin\n",
        );
        let session = parse_display_environment(
            "DISPLAY=:1\nXAUTHORITY='/home/user with spaces/.Xauthority'\nXDG_SESSION_TYPE=x11\n",
        );
        assert_eq!(manager["XAUTHORITY"], "/home/user with spaces/.Xauthority");
        assert!(!manager.contains_key("PATH"));
        assert_eq!(
            changed_display_variables(&manager, &session),
            ["WAYLAND_DISPLAY", "DISPLAY", "XDG_SESSION_TYPE"]
        );
    }
}
