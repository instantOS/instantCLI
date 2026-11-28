use super::{DoctorCheck, PrivilegeLevel};
use sudo::RunningAs;
use thiserror::Error;

pub fn check_privilege_requirements(
    check: &dyn DoctorCheck,
    is_fix: bool,
) -> Result<(), PrivilegeError> {
    let required = if is_fix {
        check.fix_privilege_level()
    } else {
        check.check_privilege_level()
    };

    let current = sudo::check();

    match (required, current) {
        (PrivilegeLevel::Root, RunningAs::User) => Err(PrivilegeError::NeedRoot),
        (PrivilegeLevel::User, RunningAs::Root) => Err(PrivilegeError::MustNotBeRoot),
        _ => Ok(()),
    }
}

/// Check if a check should be skipped based on privilege requirements and current state.
/// Returns Some(reason) if the check should be skipped, None if it can run.
pub fn skip_reason_for_privilege_level(
    required: PrivilegeLevel,
    is_root: bool,
) -> Option<&'static str> {
    match (required, is_root) {
        (PrivilegeLevel::Root, false) => Some("Requires root privileges"),
        (PrivilegeLevel::User, true) => Some("Cannot run as root"),
        _ => None,
    }
}

/// Arguments for the internal privileged batch-fix process.
///
/// `--batch-ids` is defined on the `doctor fix` subcommand, so the escalated
/// invocation must be built explicitly. Reusing the original command line
/// breaks when escalation is triggered from `doctor menu`.
fn batch_fix_args(batch_ids: &str) -> Vec<String> {
    vec![
        "doctor".to_string(),
        "fix".to_string(),
        "--batch-ids".to_string(),
        batch_ids.to_string(),
    ]
}

/// Escalate privileges and fix a batch of checks.
///
/// This runs a separate privileged process and waits for it to finish. It
/// deliberately does not exit the current process, so interactive doctor
/// sessions can refresh their results and return to the menu afterwards.
pub fn escalate_for_fix(check_ids: Vec<String>) -> Result<(), anyhow::Error> {
    use std::process::Command;

    // Join check IDs with commas for the command line
    let batch_ids = check_ids.join(",");

    // Get the current program path
    let current_exe = std::env::current_exe()
        .map_err(|e| anyhow::anyhow!("Failed to get current executable: {}", e))?;

    // Build the sudo command with the batch IDs. Do not forward the original
    // args: escalation can come from `doctor menu`, where `--batch-ids` is not
    // a valid option.
    let status = Command::new("sudo")
        .arg(&current_exe)
        .args(batch_fix_args(&batch_ids))
        .status()
        .map_err(|e| anyhow::anyhow!("Failed to execute sudo: {}", e))?;

    if !status.success() {
        let detail = status
            .code()
            .map(|code| format!("exit code {code}"))
            .unwrap_or_else(|| "terminated by a signal".to_string());
        return Err(anyhow::anyhow!(
            "Privileged fixes were cancelled or failed ({detail})"
        ));
    }

    Ok(())
}

#[derive(Debug, Error)]
pub enum PrivilegeError {
    #[error("This operation requires root privileges")]
    NeedRoot,
    #[error("This operation must not run as root for security reasons")]
    MustNotBeRoot,
}

#[cfg(test)]
mod tests {
    use super::batch_fix_args;

    #[test]
    fn escalated_batch_args_parse_as_doctor_fix() {
        let args = batch_fix_args("locale,pacman-cache");
        let matches = crate::cli_command()
            .try_get_matches_from(std::iter::once("ins".to_string()).chain(args))
            .expect("escalated batch arguments must parse");

        let (doctor, doctor_matches) = matches.subcommand().expect("doctor subcommand");
        assert_eq!(doctor, "doctor");
        let (fix, fix_matches) = doctor_matches.subcommand().expect("fix subcommand");
        assert_eq!(fix, "fix");
        assert_eq!(
            fix_matches
                .get_one::<String>("batch_ids")
                .map(String::as_str),
            Some("locale,pacman-cache")
        );
    }

    #[test]
    fn batch_ids_are_not_valid_on_doctor_menu() {
        // Regression: escalation from `doctor menu` used to append
        // `--batch-ids` to the menu command line, which clap rejected.
        assert!(
            crate::cli_command()
                .try_get_matches_from(["ins", "doctor", "menu", "--batch-ids", "pacman-cache"])
                .is_err()
        );
    }
}
