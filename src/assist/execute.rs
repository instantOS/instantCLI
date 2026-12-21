use crate::assist::utils;
use crate::common::package::{EnsureOutcome, InstallResult, ensure_all};
use crate::common::shell::shell_quote;
use crate::ui::prelude::*;
use anyhow::{Context, Result};
use std::io::IsTerminal;

use super::registry::AssistAction;

/// Execute an assist action, ensuring requirements are satisfied first.
pub fn execute_assist(assist: &AssistAction, key_sequence: &str) -> Result<()> {
    let Some(outcome) = ensure_dependencies_ready(assist, key_sequence)? else {
        return Ok(());
    };

    outcome.expose_resolved_commands()?;
    emit(
        Level::Info,
        "assist.executing",
        &format!(
            "{} Executing {}...",
            char::from(assist.icon),
            assist.description
        ),
        None,
    );

    (assist.execute)(&outcome)
        .context(format!("Failed to execute assist: {}", assist.description))?;

    emit(
        Level::Success,
        "assist.executed",
        &format!(
            "{} {} launched successfully",
            char::from(NerdFont::Check),
            assist.description
        ),
        None,
    );

    Ok(())
}

/// Install dependencies for the given assist using batched installation.
pub fn install_dependencies_for_assist(assist: &AssistAction) -> Result<EnsureOutcome> {
    ensure_all(assist.dependencies)
}

fn ensure_dependencies_ready(
    assist: &AssistAction,
    key_sequence: &str,
) -> Result<Option<EnsureOutcome>> {
    if let Some(outcome) = EnsureOutcome::probe_installed(assist.dependencies) {
        return Ok(Some(outcome));
    }

    emit(
        Level::Info,
        "assist.checking_dependencies",
        &format!(
            "{} Checking dependencies for {}...",
            char::from(NerdFont::Package),
            assist.description
        ),
        None,
    );

    let outcome = if std::io::stdout().is_terminal() {
        install_dependencies_for_assist(assist)?
    } else if install_dependencies_via_terminal(assist, key_sequence)? {
        let outcome = EnsureOutcome::probe_installed(assist.dependencies);
        if outcome.is_none() {
            emit_dependency_warning(assist);
        }
        return Ok(outcome);
    } else {
        emit(
            Level::Error,
            "assist.install_failed",
            "Terminal installation failed",
            None,
        );
        return Ok(None);
    };

    match &outcome.result {
        InstallResult::AlreadyInstalled | InstallResult::Installed => {
            if outcome.all_installed() {
                Ok(Some(outcome))
            } else {
                emit_dependency_warning(assist);
                Ok(None)
            }
        }
        InstallResult::Declined => {
            emit(
                Level::Info,
                "assist.cancelled",
                "Assist execution cancelled.",
                None,
            );
            Ok(None)
        }
        InstallResult::NotAvailable { name, hint } => {
            emit(
                Level::Warn,
                "assist.not_available",
                &format!(
                    "{} {} is not available: {}",
                    char::from(NerdFont::Warning),
                    name,
                    hint
                ),
                None,
            );
            Ok(None)
        }
        InstallResult::Failed { reason } => {
            emit(
                Level::Error,
                "assist.install_failed",
                &format!("{} {}", char::from(NerdFont::CrossCircle), reason),
                None,
            );
            Ok(None)
        }
    }
}

fn install_dependencies_via_terminal(assist: &AssistAction, key_sequence: &str) -> Result<bool> {
    let binary = std::env::current_exe()?;
    let command = format!(
        "{} assist install-deps --key-sequence {}",
        shell_quote(&binary.to_string_lossy()),
        shell_quote(key_sequence)
    );
    let title = format!("Install dependencies for {}", assist.description);
    Ok(utils::run_installation_in_terminal(&command, &title)?.success())
}

fn emit_dependency_warning(assist: &AssistAction) {
    emit(
        Level::Warn,
        "assist.dependencies_not_met",
        &format!(
            "{} Dependencies not met for {}",
            char::from(NerdFont::Warning),
            assist.description
        ),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::deps::{FLAMESHOT, MPV};
    use crate::dot::test_util::EnvGuard;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    #[serial_test::serial]
    fn assist_commands_prefer_native_and_preserve_flatpak_arguments() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let _path = EnvGuard::set("PATH", dir.path());
        let flatpak = dir.path().join("flatpak");
        std::fs::write(
            &flatpak,
            "#!/bin/sh\ncase $1 in info) exit 0;; run) printf '%s\\n' \"$@\";; *) exit 1;; esac\n",
        )?;
        std::fs::set_permissions(&flatpak, std::fs::Permissions::from_mode(0o755))?;
        let deps = [&FLAMESHOT, &MPV];
        let ready = EnsureOutcome::probe_installed(&deps).context("Flatpak probes failed")?;
        for (dep, id) in [
            (&FLAMESHOT, "org.flameshot.Flameshot"),
            (&MPV, "io.mpv.Mpv"),
        ] {
            let tool = ready.command(dep).context("missing command")?;
            let output = tool.command().arg("extra").output()?;
            assert_eq!(
                String::from_utf8(output.stdout)?,
                format!("run\n{id}\nextra\n")
            );
        }
        let native = dir.path().join("mpv");
        std::fs::copy(&flatpak, &native)?;
        let ready = ensure_all(&deps)?;
        assert_eq!(ready.command(&MPV).context("mpv")?.program(), native);
        Ok(())
    }
}
