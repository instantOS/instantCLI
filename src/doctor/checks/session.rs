//! Reconcile the systemd user environment with the local graphical session.

use std::path::Path;

use anyhow::Result;
use async_trait::async_trait;

use super::{CheckStatus, DoctorCheck, PrivilegeLevel};
use crate::common::display_server::wayland_socket_reachable;
use crate::common::systemd::{
    DisplayEnvironment, changed_display_variables, current_display_environment,
    manager_display_environment, sync_display_environment,
};

const SYSTEMCTL: &str = "systemctl";

#[derive(Default)]
pub struct SessionEnvironmentCheck;

/// Without a local session to copy from, retain manager variables unless the
/// Wayland endpoint is demonstrably stale.
fn desired_environment(
    manager: &DisplayEnvironment,
    session: Option<DisplayEnvironment>,
    reachable: impl Fn(&str) -> Option<bool>,
) -> DisplayEnvironment {
    if let Some(session) = session {
        return session;
    }
    let mut desired = manager.clone();
    if manager
        .get("WAYLAND_DISPLAY")
        .and_then(|value| value.to_str())
        .and_then(reachable)
        == Some(false)
    {
        desired.remove("WAYLAND_DISPLAY");
        desired.remove("WAYLAND_SOCKET");
        if manager
            .get("XDG_SESSION_TYPE")
            .is_some_and(|kind| kind == "wayland")
        {
            if manager.contains_key("DISPLAY") {
                desired.insert("XDG_SESSION_TYPE", "x11".into());
            } else {
                desired.remove("XDG_SESSION_TYPE");
            }
        }
    }
    desired
}

fn read_environments() -> Result<(DisplayEnvironment, DisplayEnvironment)> {
    let manager = manager_display_environment(Path::new(SYSTEMCTL))?;
    let desired = desired_environment(
        &manager,
        current_display_environment(),
        wayland_socket_reachable,
    );
    Ok((manager, desired))
}

#[async_trait]
impl DoctorCheck for SessionEnvironmentCheck {
    fn name(&self) -> &'static str {
        "Session Environment"
    }

    fn id(&self) -> &'static str {
        "session-environment"
    }

    fn check_privilege_level(&self) -> PrivilegeLevel {
        PrivilegeLevel::User
    }

    fn fix_privilege_level(&self) -> PrivilegeLevel {
        PrivilegeLevel::User
    }

    async fn execute(&self) -> CheckStatus {
        let Ok(Ok((manager, desired))) = tokio::task::spawn_blocking(read_environments).await
        else {
            return CheckStatus::Skipped("systemd user manager not available".to_string());
        };
        let changed = changed_display_variables(&manager, &desired);
        if changed.is_empty() {
            CheckStatus::Pass("systemd user display environment is consistent".to_string())
        } else {
            CheckStatus::Fail {
                message: format!(
                    "systemd user environment has missing, stale, or mismatched display variables ({})",
                    changed.join(", ")
                ),
                fixable: true,
            }
        }
    }

    fn remediation_message(&self) -> Option<String> {
        Some(
            "Re-sync the systemd user environment with the graphical session. \
             Already running apps keep their environment until restarted."
                .to_string(),
        )
    }

    async fn fix(&self) -> Result<()> {
        tokio::task::spawn_blocking(|| {
            let (manager, desired) = read_environments()?;
            sync_display_environment(Path::new(SYSTEMCTL), &manager, &desired)?;
            Ok(())
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_session_replaces_wrong_values_and_removes_old_variables() {
        let manager = [
            ("DISPLAY", ":0".into()),
            ("WAYLAND_DISPLAY", "wayland-1".into()),
            ("XDG_SESSION_TYPE", "wayland".into()),
        ]
        .into();
        let session = [("DISPLAY", ":1".into()), ("XDG_SESSION_TYPE", "x11".into())].into();
        let desired = desired_environment(&manager, Some(session), |_| Some(true));
        assert_eq!(desired["DISPLAY"], ":1");
        assert_eq!(
            changed_display_variables(&manager, &desired),
            ["WAYLAND_DISPLAY", "DISPLAY", "XDG_SESSION_TYPE",]
        );
    }

    #[test]
    fn headless_check_only_repairs_proven_stale_wayland_settings() {
        let manager = [
            ("DISPLAY", ":0".into()),
            ("WAYLAND_DISPLAY", "wayland-1".into()),
            ("WAYLAND_SOCKET", "7".into()),
            ("XDG_SESSION_TYPE", "wayland".into()),
        ]
        .into();
        for reachable in [Some(true), None] {
            assert_eq!(desired_environment(&manager, None, |_| reachable), manager);
        }
        let desired = desired_environment(&manager, None, |_| Some(false));
        assert_eq!(desired["DISPLAY"], ":0");
        assert_eq!(desired["XDG_SESSION_TYPE"], "x11");
        assert!(!desired.contains_key("WAYLAND_DISPLAY"));
        assert!(!desired.contains_key("WAYLAND_SOCKET"));
    }
}
