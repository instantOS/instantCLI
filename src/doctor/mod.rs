use anyhow::Result;
use clap::Subcommand;
use clap_complete::engine::ArgValueCompleter;
use colored::*;
use comfy_table::{Attribute, Cell, Color, ContentArrangement, Row, Table, presets::UTF8_FULL};
use indicatif::{ProgressBar, ProgressStyle};
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Subcommand, Debug, Clone)]
pub enum DoctorCommands {
    /// List all available health checks
    List,
    /// Run a specific health check
    Run {
        /// Name of the check to run
        #[arg(add = ArgValueCompleter::new(crate::completions::check_name_completion))]
        name: String,
    },
    /// Open the interactive diagnostics menu
    Menu,
    /// Apply fix for a specific health check
    Fix {
        /// Name of the check to fix
        #[arg(
            value_name = "NAME",
            add = ArgValueCompleter::new(crate::completions::check_name_completion)
        )]
        name: Option<String>,
        /// Fix all failing checks
        #[arg(long, conflicts_with = "name")]
        all: bool,
        /// Internal: Comma-separated list of check IDs to fix (used for batch mode after escalation)
        ///
        /// Note: when restarted with sudo, the original `NAME` argument may still be present;
        /// we intentionally allow both and prefer `--batch-ids`.
        #[arg(long, hide = true)]
        batch_ids: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PrivilegeLevel {
    User, // Must run as normal user
    Root, // Must run as root
    Any,  // Can run as either
}

#[derive(Debug, Clone)]
pub enum CheckStatus {
    Pass(String),
    Warning { message: String, fixable: bool },
    Fail { message: String, fixable: bool },
    Skipped(String),
}

impl CheckStatus {
    pub fn message(&self) -> &str {
        match self {
            CheckStatus::Pass(msg) => msg.as_str(),
            CheckStatus::Warning { message, .. } => message.as_str(),
            CheckStatus::Fail { message, .. } => message.as_str(),
            CheckStatus::Skipped(msg) => msg.as_str(),
        }
    }

    pub fn is_success(&self) -> bool {
        matches!(self, CheckStatus::Pass(_))
    }

    pub fn is_skipped(&self) -> bool {
        matches!(self, CheckStatus::Skipped(_))
    }

    pub fn is_fixable(&self) -> bool {
        match self {
            CheckStatus::Pass(_) => false,
            CheckStatus::Warning { fixable, .. } => *fixable,
            CheckStatus::Fail { fixable, .. } => *fixable,
            CheckStatus::Skipped(_) => false,
        }
    }

    pub fn status_text(&self) -> &'static str {
        match self {
            CheckStatus::Pass(_) => "PASS",
            CheckStatus::Warning { .. } => "WARN",
            CheckStatus::Fail { .. } => "FAIL",
            CheckStatus::Skipped(_) => "SKIP",
        }
    }

    pub fn status_color(&self) -> Color {
        match self {
            CheckStatus::Pass(_) => Color::Green,
            CheckStatus::Warning { .. } => Color::Yellow,
            CheckStatus::Fail { .. } => Color::Red,
            CheckStatus::Skipped(_) => Color::DarkGrey,
        }
    }

    pub fn color_status(&self) -> impl std::fmt::Display {
        match self {
            CheckStatus::Pass(_) => "PASS".green(),
            CheckStatus::Warning { .. } => "WARN".yellow(),
            CheckStatus::Fail { .. } => "FAIL".red(),
            CheckStatus::Skipped(_) => "SKIP".dimmed(),
        }
    }

    pub fn fixable_indicator(&self) -> &'static str {
        match self {
            CheckStatus::Pass(_) => "",
            CheckStatus::Warning { fixable: true, .. } => " (fixable)",
            CheckStatus::Warning { fixable: false, .. } => "",
            CheckStatus::Fail { fixable: true, .. } => " (fixable)",
            CheckStatus::Fail { fixable: false, .. } => " (not fixable)",
            CheckStatus::Skipped(_) => "",
        }
    }

    /// Returns a priority value for sorting (lower = more important, shown first)
    /// Order: Fail (0) -> Warning (1) -> Pass (2) -> Skipped (3)
    pub fn sort_priority(&self) -> u8 {
        match self {
            CheckStatus::Fail { .. } => 0,
            CheckStatus::Warning { .. } => 1,
            CheckStatus::Pass(_) => 2,
            CheckStatus::Skipped(_) => 3,
        }
    }

    /// Get color for a status text string (for display purposes)
    pub fn color_for_status_text(status_text: &str) -> Color {
        match status_text {
            "PASS" => Color::Green,
            "WARN" => Color::Yellow,
            "FAIL" => Color::Red,
            "SKIP" => Color::DarkGrey,
            _ => Color::White,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub name: String,
    pub check_id: String,
    pub status: CheckStatus,
    /// Guidance for resolving this result. This may describe an automatic fix
    /// or instructions the user has to follow manually; `status.is_fixable()`
    /// says whether the doctor can apply it automatically in this state.
    pub remediation_message: Option<String>,
    pub details: Option<String>,
}

pub struct DetailedCheckStatus {
    pub status: CheckStatus,
    pub details: Option<String>,
}

impl From<CheckStatus> for DetailedCheckStatus {
    fn from(status: CheckStatus) -> Self {
        Self {
            status,
            details: None,
        }
    }
}

impl Display for CheckResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {} - {}",
            self.name.bold(),
            self.status.color_status(),
            self.status.message()
        )
    }
}

#[async_trait::async_trait]
pub trait DoctorCheck: Send + Sync {
    fn name(&self) -> &'static str;
    fn id(&self) -> &'static str; // Machine-readable identifier

    async fn execute(&self) -> CheckStatus;

    async fn execute_detailed(&self) -> DetailedCheckStatus {
        self.execute().await.into()
    }

    /// Human-readable remediation guidance for this check.
    ///
    /// This is used for both automatic fixes and manual remediation. Whether
    /// the doctor can apply the fix automatically is decided per result by
    /// [`CheckStatus::is_fixable`], not by whether this message is present.
    fn remediation_message(&self) -> Option<String> {
        None
    }
    async fn fix(&self) -> Result<()> {
        Ok(())
    }

    // NEW: Privilege requirements
    fn check_privilege_level(&self) -> PrivilegeLevel {
        PrivilegeLevel::Any
    }
    fn fix_privilege_level(&self) -> PrivilegeLevel {
        PrivilegeLevel::Any
    }
}

pub mod checks;
pub mod cli;
pub mod fix;
pub mod privileges;
pub mod registry;
pub mod run;
pub mod ui;

pub use cli::handle_doctor_command;

const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

async fn execute_check_safely(
    check: &(dyn DoctorCheck + Send + Sync),
    timeout: std::time::Duration,
) -> DetailedCheckStatus {
    use futures_util::FutureExt;
    use std::panic::AssertUnwindSafe;

    match AssertUnwindSafe(tokio::time::timeout(timeout, check.execute_detailed()))
        .catch_unwind()
        .await
    {
        Ok(Ok(detailed)) => detailed,
        Ok(Err(_elapsed)) => DetailedCheckStatus {
            status: CheckStatus::Fail {
                message: format!("Check timed out after {} seconds", timeout.as_secs()),
                fixable: false,
            },
            details: Some(
                "The check did not finish in time. An external command may be hanging or the check may contain a bug."
                    .to_string(),
            ),
        },
        Err(payload) => {
            let panic_message = panic_payload_message(payload);
            DetailedCheckStatus {
                status: CheckStatus::Fail {
                    message: format!("Check panicked: {panic_message}"),
                    fixable: false,
                },
                details: Some(
                    "The check crashed unexpectedly. Please report this as a doctor bug."
                        .to_string(),
                ),
            }
        }
    }
}

fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_string()
    }
}

pub async fn run_all_checks(
    checks: Vec<Box<dyn DoctorCheck + Send + Sync>>,
    max_concurrency: usize,
) -> Vec<CheckResult> {
    use privileges::skip_reason_for_privilege_level;
    use std::sync::Arc;
    use sudo::RunningAs;
    use tokio::task::{Id, JoinSet};

    // Check privileges once before spawning any tasks
    let is_root = matches!(sudo::check(), RunningAs::Root);

    let total = checks.len();
    let completed = Arc::new(AtomicUsize::new(0));

    // Create progress bar
    let pb = ProgressBar::new(total as u64);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} {msg} [{bar:30.cyan/blue}] {pos}/{len}")
            .unwrap()
            .progress_chars("█▓░"),
    );
    pb.set_message("Running health checks...");
    pb.enable_steady_tick(std::time::Duration::from_millis(100));

    let check_meta: Vec<(String, String)> = checks
        .iter()
        .map(|check| (check.name().to_string(), check.id().to_string()))
        .collect();

    let max_concurrency = max_concurrency.max(1);
    let mut join_set: JoinSet<(usize, CheckResult)> = JoinSet::new();
    let mut task_indexes: std::collections::HashMap<Id, usize> = std::collections::HashMap::new();
    let mut pending = checks.into_iter().enumerate();
    let mut results: Vec<Option<CheckResult>> = vec![None; total];

    let spawn_check =
        |join_set: &mut JoinSet<(usize, CheckResult)>,
         task_indexes: &mut std::collections::HashMap<Id, usize>,
         (index, check): (usize, Box<dyn DoctorCheck + Send + Sync>)| {
            let completed = Arc::clone(&completed);
            let pb = pb.clone();

            let handle = join_set.spawn(async move {
                let name = check.name().to_string();
                let check_id = check.id().to_string();
                let remediation_message = check.remediation_message();

                // Check privilege requirements before running
                let detailed = if let Some(skip_reason) =
                    skip_reason_for_privilege_level(check.check_privilege_level(), is_root)
                {
                    CheckStatus::Skipped(skip_reason.to_string()).into()
                } else {
                    execute_check_safely(check.as_ref(), CHECK_TIMEOUT).await
                };

                // Update progress
                let done = completed.fetch_add(1, Ordering::SeqCst) + 1;
                pb.set_position(done as u64);

                (
                    index,
                    CheckResult {
                        name,
                        check_id,
                        status: detailed.status,
                        remediation_message,
                        details: detailed.details,
                    },
                )
            });
            task_indexes.insert(handle.id(), index);
        };

    for _ in 0..max_concurrency {
        if let Some(item) = pending.next() {
            spawn_check(&mut join_set, &mut task_indexes, item);
        } else {
            break;
        }
    }

    while let Some(joined) = join_set.join_next_with_id().await {
        match joined {
            Ok((task_id, (index, result))) => {
                task_indexes.remove(&task_id);
                results[index] = Some(result);
            }
            Err(error) => {
                if let Some(index) = task_indexes.remove(&error.id()) {
                    let (name, check_id) = &check_meta[index];
                    results[index] = Some(CheckResult {
                        name: name.clone(),
                        check_id: check_id.clone(),
                        status: CheckStatus::Fail {
                            message: format!("Check task failed: {error}"),
                            fixable: false,
                        },
                        remediation_message: None,
                        details: Some(
                            "The doctor could not complete this check. Please report this as a doctor bug."
                                .to_string(),
                        ),
                    });
                }
            }
        }

        if let Some(item) = pending.next() {
            spawn_check(&mut join_set, &mut task_indexes, item);
        }
    }

    pb.finish_and_clear();
    results.into_iter().flatten().collect()
}

// Unified table output functions
fn format_privilege_label(check: &PrivilegeLevel, fix: &PrivilegeLevel) -> &'static str {
    match (check, fix) {
        (PrivilegeLevel::Any, PrivilegeLevel::Any) => "Any",
        (PrivilegeLevel::Any, PrivilegeLevel::User) => "User (fix)",
        (PrivilegeLevel::Any, PrivilegeLevel::Root) => "Root (fix)",
        (PrivilegeLevel::User, PrivilegeLevel::User) => "User only",
        (PrivilegeLevel::Root, _) => "Root required",
        _ => "Mixed",
    }
}

pub fn print_check_list_table(checks: &[Box<dyn DoctorCheck + Send + Sync>]) {
    use crate::ui::prelude::*;

    match get_output_format() {
        crate::ui::OutputFormat::Json => print_check_list_json(checks),
        crate::ui::OutputFormat::Text => print_check_list_text(checks),
    }
}

fn print_check_list_json(checks: &[Box<dyn DoctorCheck + Send + Sync>]) {
    use crate::ui::prelude::*;

    let checks_data: Vec<_> = checks
        .iter()
        .map(|check| {
            let privileges = format_privilege_label(
                &check.check_privilege_level(),
                &check.fix_privilege_level(),
            );
            let remediation_message = check.remediation_message();

            serde_json::json!({
                "id": check.id(),
                "name": check.name(),
                "has_remediation": remediation_message.is_some(),
                "remediation_message": remediation_message,
                "privileges": privileges,
                "check_privilege": format!("{:?}", check.check_privilege_level()),
                "fix_privilege": format!("{:?}", check.fix_privilege_level()),
            })
        })
        .collect();

    emit(
        Level::Info,
        "doctor.check_list",
        "Doctor check list",
        Some(serde_json::json!({
            "checks": checks_data,
            "count": checks_data.len(),
        })),
    );
}

fn print_check_list_text(checks: &[Box<dyn DoctorCheck + Send + Sync>]) {
    use crate::ui::nerd_font::NerdFont;

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(Row::from(vec![
            Cell::new("ID")
                .fg(Color::Blue)
                .add_attribute(Attribute::Bold),
            Cell::new("Name").add_attribute(Attribute::Bold),
            Cell::new("Remediation").add_attribute(Attribute::Bold),
            Cell::new("Privileges").add_attribute(Attribute::Bold),
        ]));

    for check in checks {
        let remediation = if check.remediation_message().is_some() {
            char::from(NerdFont::Check)
        } else {
            char::from(NerdFont::Cross)
        };
        let privileges =
            format_privilege_label(&check.check_privilege_level(), &check.fix_privilege_level());

        table.add_row(Row::from(vec![
            Cell::new(check.id()),
            Cell::new(check.name()),
            Cell::new(remediation),
            Cell::new(privileges),
        ]));
    }

    println!("{}", "Available Health Checks:".bold());
    println!("{table}");
    println!();
    let bin = env!("CARGO_BIN_NAME");
    println!("Usage:");
    println!("  {bin} doctor menu       Open the interactive diagnostics menu");
    println!("  {bin} doctor run <id>   Run a specific check");
    println!("  {bin} doctor fix <id>   Apply fix for a specific check");
    println!("  {bin} doctor            Run all checks and print the results");
}

pub fn print_results_table(results: &[CheckResult]) {
    use crate::ui::prelude::*;

    match get_output_format() {
        crate::ui::OutputFormat::Json => {
            let results_data: Vec<_> = results
                .iter()
                .map(|result| {
                    serde_json::json!({
                        "name": result.name,
                        "id": result.check_id,
                        "status": result.status.status_text(),
                        "success": result.status.is_success(),
                        "fixable": result.status.is_fixable(),
                        "message": result.status.message(),
                        "fixable_indicator": result.status.fixable_indicator(),
                        "remediation_message": result.remediation_message,
                    })
                })
                .collect();

            let success_count = results.iter().filter(|r| r.status.is_success()).count();
            let failure_count = results.iter().filter(|r| !r.status.is_success()).count();
            let fixable_count = results.iter().filter(|r| r.status.is_fixable()).count();

            emit(
                Level::Info,
                "doctor.results",
                "Doctor results",
                Some(serde_json::json!({
                    "results": results_data,
                    "summary": {
                        "total": results.len(),
                        "success": success_count,
                        "failures": failure_count,
                        "fixable": fixable_count,
                    }
                })),
            );
        }
        crate::ui::OutputFormat::Text => {
            // Sort results: Fail -> Warning -> Pass -> Skipped
            let mut sorted_results: Vec<_> = results.iter().collect();
            sorted_results.sort_by_key(|r| r.status.sort_priority());

            let mut table = Table::new();
            table
                .load_preset(UTF8_FULL)
                .set_content_arrangement(ContentArrangement::Dynamic)
                .set_header(Row::from(vec![
                    Cell::new("Check").add_attribute(Attribute::Bold),
                    Cell::new("Status").add_attribute(Attribute::Bold),
                    Cell::new("Message").add_attribute(Attribute::Bold),
                ]));

            for result in sorted_results {
                let status_cell =
                    Cell::new(result.status.status_text()).fg(result.status.status_color());
                let check_cell = Cell::new(&result.name).fg(result.status.status_color());

                let msg = format!(
                    "{}{}",
                    result.status.message(),
                    result.status.fixable_indicator()
                );

                table.add_row(Row::from(vec![check_cell, status_cell, Cell::new(msg)]));
            }

            println!("{}", "System Health Check Results:".bold());
            println!("{table}");

            // Show hint for skipped checks
            let skipped_results: Vec<_> =
                results.iter().filter(|r| r.status.is_skipped()).collect();
            if !skipped_results.is_empty() {
                let is_root = matches!(sudo::check(), sudo::RunningAs::Root);
                let bin = env!("CARGO_BIN_NAME");

                println!();
                if is_root {
                    // Running as root, some user-only checks were skipped
                    println!(
                        "{} {} checks were skipped because they cannot run as root.",
                        "Hint:".dimmed(),
                        skipped_results.len()
                    );
                    println!(
                        "      Run `{}` as a regular user to run those checks.",
                        bin.dimmed()
                    );
                } else {
                    // Running as user, some root-only checks were skipped
                    println!(
                        "{} {} checks were skipped because they require root privileges.",
                        "Hint:".dimmed(),
                        skipped_results.len()
                    );
                    println!(
                        "      Run `sudo {} doctor` to run those checks.",
                        bin.dimmed()
                    );
                }
            }
        }
    }
}

pub fn print_single_check_result_table(result: &CheckResult) {
    use crate::ui::prelude::*;

    match get_output_format() {
        crate::ui::OutputFormat::Json => {
            emit(
                Level::Info,
                "doctor.single_result",
                "Doctor single result",
                Some(serde_json::json!({
                    "name": result.name,
                    "id": result.check_id,
                    "status": result.status.status_text(),
                    "success": result.status.is_success(),
                    "fixable": result.status.is_fixable(),
                    "message": result.status.message(),
                    "fixable_indicator": result.status.fixable_indicator(),
                    "remediation_message": result.remediation_message,
                    "details": result.details,
                    "needs_fix": matches!(result.status, CheckStatus::Fail { .. }),
                })),
            );
        }
        crate::ui::OutputFormat::Text => {
            let msg = format!(
                "{}{}",
                result.status.message(),
                result.status.fixable_indicator()
            );

            println!("{}", "Health Check Result:".bold());
            println!("  {} {}", "Check:".bold(), result.name);
            println!("  {} {}", "ID:".bold(), result.check_id.dimmed());
            println!("  {} {}", "Status:".bold(), result.status.color_status());
            print_wrapped_field("Message:", &msg, 80, 2);

            if let Some(details) = &result.details {
                println!();
                print_wrapped_field("Details:", details, 100, 2);
            }

            if matches!(
                result.status,
                CheckStatus::Fail { .. } | CheckStatus::Warning { .. }
            ) {
                if let Some(ref msg) = result.remediation_message {
                    if result.status.is_fixable() {
                        println!();
                        println!("  {} {msg}", "Automatic fix:".bold().yellow());
                        println!(
                            "  {} {} doctor fix {}",
                            "Run:".bold(),
                            env!("CARGO_BIN_NAME"),
                            result.check_id
                        );
                    } else {
                        println!();
                        println!("  {} {msg}", "Manual remediation:".bold().red());
                    }
                } else if matches!(result.status, CheckStatus::Fail { .. }) {
                    println!();
                    println!("  {}", "Manual intervention required.".bold().red());
                }
            }
        }
    }
}

fn print_wrapped_field(label: &str, value: &str, max_width: usize, indent: usize) {
    let prefix = format!("{}{} ", " ".repeat(indent), label.bold());
    let visible_prefix_width = indent + label.chars().count() + 1;
    let continuation = " ".repeat(visible_prefix_width);
    let available_width = max_width.saturating_sub(visible_prefix_width).max(24);
    let mut is_first_output_line = true;

    for raw_line in value.lines() {
        let mut current = String::new();

        for word in raw_line.split_whitespace() {
            let current_len = current.chars().count();
            let word_len = word.chars().count();
            if current_len > 0 && current_len + 1 + word_len > available_width {
                let line_prefix = if is_first_output_line {
                    prefix.as_str()
                } else {
                    continuation.as_str()
                };
                println!("{line_prefix}{current}");
                is_first_output_line = false;
                current.clear();
            }

            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(word);
        }

        let line_prefix = if is_first_output_line {
            prefix.as_str()
        } else {
            continuation.as_str()
        };
        if current.is_empty() {
            println!("{line_prefix}");
        } else {
            println!("{line_prefix}{current}");
        }
        is_first_output_line = false;
    }
}

pub fn print_fix_summary_table(check_name: &str, before_status: &str, after_status: &str) {
    use crate::ui::prelude::*;

    match get_output_format() {
        crate::ui::OutputFormat::Json => {
            emit(
                Level::Info,
                "doctor.fix_summary",
                "Doctor fix summary",
                Some(serde_json::json!({
                    "check": check_name,
                    "before_status": before_status,
                    "after_status": after_status,
                    "success": after_status == "PASS",
                })),
            );
        }
        crate::ui::OutputFormat::Text => {
            let mut table = Table::new();
            table
                .load_preset(UTF8_FULL)
                .set_content_arrangement(ContentArrangement::Dynamic)
                .set_header(Row::from(
                    vec!["Check", "Before Status", "After Status"]
                        .into_iter()
                        .map(|s| Cell::new(s).add_attribute(Attribute::Bold))
                        .collect::<Vec<_>>(),
                ));

            table.add_row(Row::from(vec![
                Cell::new(check_name),
                Cell::new(before_status).fg(CheckStatus::color_for_status_text(before_status)),
                Cell::new(after_status).fg(CheckStatus::color_for_status_text(after_status)),
            ]));

            println!("{}", "Fix Summary:".bold());
            println!("{table}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;

    struct PanickingCheck;

    #[async_trait]
    impl DoctorCheck for PanickingCheck {
        fn name(&self) -> &'static str {
            "Panicking Check"
        }

        fn id(&self) -> &'static str {
            "panicking-check"
        }

        async fn execute(&self) -> CheckStatus {
            panic!("simulated check panic")
        }
    }

    struct HangingCheck;

    #[async_trait]
    impl DoctorCheck for HangingCheck {
        fn name(&self) -> &'static str {
            "Hanging Check"
        }

        fn id(&self) -> &'static str {
            "hanging-check"
        }

        async fn execute(&self) -> CheckStatus {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            CheckStatus::Pass("finished".to_string())
        }
    }

    #[tokio::test]
    async fn panicking_check_is_reported_as_a_failure() {
        let result = execute_check_safely(&PanickingCheck, std::time::Duration::from_secs(1)).await;

        match result.status {
            CheckStatus::Fail { message, fixable } => {
                assert!(!fixable);
                assert!(message.contains("simulated check panic"));
            }
            other => panic!("expected failure, got {other:?}"),
        }
        assert!(result.details.is_some());
    }

    #[tokio::test]
    async fn hanging_check_times_out_and_is_reported() {
        let result =
            execute_check_safely(&HangingCheck, std::time::Duration::from_millis(10)).await;

        match result.status {
            CheckStatus::Fail { message, fixable } => {
                assert!(!fixable);
                assert!(message.contains("timed out"));
            }
            other => panic!("expected timeout failure, got {other:?}"),
        }
        assert!(result.details.is_some());
    }
}
