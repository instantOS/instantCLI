use std::io::IsTerminal;
use std::process::{Command, Stdio};

use anyhow::Result;

use crate::ui::catppuccin::{colors, hex_to_ansi_bg, hex_to_ansi_fg};
use crate::ui::nerd_font::NerdFont;

use super::shared::{
    FzfCommandOptions, apply_fzf_command_options, base_fzf_command, build_padded_item,
    run_fzf_with_input,
};
use super::{
    ConfirmBuilder, ConfirmOption, FzfBuilder, InputBuilder, MessageBuilder, PasswordBuilder,
};
use crate::menu_utils::fzf::types::{ConfirmResult, DialogOutcome, Header};
use crate::menu_utils::fzf::utils::get_terminal_dimensions;
use crate::menu_utils::fzf::wrapper::{FzfWrapper, fzf_was_cancelled};

// ---------------------------------------------------------------------------
// InputBuilder
// ---------------------------------------------------------------------------

impl InputBuilder {
    pub fn input_dialog(self) -> Result<DialogOutcome<String>> {
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            return match resp {
                crate::menu_utils::mock::MockResponse::InputString(s) => {
                    Ok(DialogOutcome::Submitted(s))
                }
                crate::menu_utils::mock::MockResponse::InputCancelled => {
                    Ok(DialogOutcome::Cancelled)
                }
                other => panic!("Mock: expected input response, got {other:?}"),
            };
        }

        let mut cmd = base_fzf_command();
        cmd.arg("--print-query").arg("--no-info");
        apply_fzf_command_options(
            &mut cmd,
            &self.shared,
            FzfCommandOptions {
                prompt_suffix: Some(" "),
                header: self
                    .shared
                    .header
                    .as_ref()
                    .map(|header| header.to_fzf_string()),
                include_additional_args: true,
                cursor: None,
                responsive_layout: true,
            },
        );

        if let Some(query) = &self.shared.initial_query {
            cmd.arg("-q").arg(query);
        }

        if let Some(ghost) = &self.ghost_text {
            cmd.arg("--ghost").arg(ghost);
        }

        let output = run_fzf_with_input(cmd, b"", self.shared.gamepad_navigation)?;

        if fzf_was_cancelled(&output)? {
            return Ok(DialogOutcome::Cancelled);
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = stdout.trim_end_matches(['\r', '\n']).split('\n').collect();

        if let Some(query) = lines.first() {
            Ok(DialogOutcome::Submitted((*query).to_string()))
        } else {
            Ok(DialogOutcome::Submitted(String::new()))
        }
    }
}

// ---------------------------------------------------------------------------
// PasswordBuilder
// ---------------------------------------------------------------------------

impl PasswordBuilder {
    pub fn password_dialog(self) -> Result<DialogOutcome<String>> {
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            return match resp {
                crate::menu_utils::mock::MockResponse::PasswordString(s) => {
                    let _ = self.confirm;
                    Ok(DialogOutcome::Submitted(s))
                }
                crate::menu_utils::mock::MockResponse::PasswordCancelled => {
                    Ok(DialogOutcome::Cancelled)
                }
                other => panic!("Mock: expected password response, got {other:?}"),
            };
        }

        let confirm = self.confirm;
        let prompt = self.shared.prompt.clone();
        let header_str = self.shared.header.as_ref().map(|h| h.to_fzf_string());

        loop {
            let pass1 = run_password_prompt(
                prompt.as_deref(),
                header_str.as_deref(),
                self.unlimited_length,
            )?;

            if !confirm {
                return Ok(pass1);
            }

            let pass1_str = match pass1 {
                DialogOutcome::Submitted(s) => s,
                _ => return Ok(pass1),
            };

            let pass2 = run_password_prompt(Some("Confirm password"), None, self.unlimited_length)?;

            let pass2_str = match pass2 {
                DialogOutcome::Submitted(s) => s,
                _ => return Ok(pass2),
            };

            if pass1_str == pass2_str {
                return Ok(DialogOutcome::Submitted(pass1_str));
            }

            FzfWrapper::message("Passwords do not match. Please try again.")?;
        }
    }
}

fn run_password_prompt(
    prompt: Option<&str>,
    header: Option<&str>,
    unlimited_length: bool,
) -> Result<DialogOutcome<String>> {
    crate::common::package::expose_dependency_commands(&[&crate::common::deps::GUM])?;
    let mut cmd = Command::new("gum");
    cmd.arg("input").arg("--password");
    if unlimited_length {
        cmd.args(["--char-limit", "0"]);
    }

    if let Some(p) = prompt {
        cmd.arg("--prompt").arg(format!("{p} "));
    }

    cmd.arg("--padding").arg("1 2");
    cmd.arg("--width").arg("60");

    if let Some(h) = header {
        cmd.arg("--placeholder").arg(h);
    } else {
        cmd.arg("--placeholder").arg("Enter your password");
    }

    let child = cmd
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn();

    match child {
        Ok(child) => {
            let output = child.wait_with_output()?;

            if let Some(code) = output.status.code()
                && (code == 130 || code == 143)
            {
                return Ok(DialogOutcome::Cancelled);
            }

            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                Ok(DialogOutcome::Submitted(
                    stdout.trim_end_matches(['\r', '\n']).to_string(),
                ))
            } else {
                fallback_password_input(prompt, header)
            }
        }
        Err(_) => fallback_password_input(prompt, header),
    }
}

pub(crate) fn fallback_password_label(prompt: Option<&str>, placeholder: Option<&str>) -> String {
    match (prompt, placeholder) {
        (Some(p), Some(h)) if !h.is_empty() => format!("{p} [{h}]"),
        (Some(p), _) => p.to_string(),
        (None, Some(h)) if !h.is_empty() => format!("[{h}]"),
        _ => "Enter password".to_string(),
    }
}

fn fallback_password_input(
    prompt: Option<&str>,
    placeholder: Option<&str>,
) -> Result<DialogOutcome<String>> {
    let label = fallback_password_label(prompt, placeholder);
    match dialoguer::Password::new()
        .with_prompt(&label)
        .allow_empty_password(true)
        .interact()
    {
        Ok(password) => Ok(DialogOutcome::Submitted(password)),
        Err(dialoguer::Error::IO(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Ok(DialogOutcome::Cancelled)
        }
        // No TTY (piped scripts, tests): fall back to plain stdin read where
        // echo suppression is irrelevant. Strip only the line ending so edge
        // spaces in secrets survive.
        Err(dialoguer::Error::IO(error))
            if error.kind() == std::io::ErrorKind::NotConnected
                && !std::io::stdin().is_terminal() =>
        {
            use std::io::Write as _;

            // `label` may already end in ':' (e.g. default "Enter password:").
            // dialoguer prints the prompt verbatim, but this plain-stdin path
            // appends its own separator, so avoid emitting a doubled colon.
            let separator = if label.trim_end().ends_with(':') {
                " "
            } else {
                ": "
            };
            eprint!("{label}{separator}");
            let _ = std::io::stderr().flush();
            let mut password = String::new();
            let bytes = std::io::stdin().read_line(&mut password)?;
            if bytes == 0 {
                return Ok(DialogOutcome::Cancelled);
            }
            Ok(DialogOutcome::Submitted(
                password.trim_end_matches(['\r', '\n']).to_string(),
            ))
        }
        Err(error) => Err(anyhow::anyhow!("{error}")),
    }
}

// ---------------------------------------------------------------------------
// ConfirmBuilder
// ---------------------------------------------------------------------------

impl ConfirmBuilder {
    pub fn confirm_dialog(mut self) -> Result<ConfirmResult> {
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            return match resp {
                crate::menu_utils::mock::MockResponse::ConfirmYes => Ok(ConfirmResult::Yes),
                crate::menu_utils::mock::MockResponse::ConfirmNo => Ok(ConfirmResult::No),
                crate::menu_utils::mock::MockResponse::ConfirmCancelled => {
                    Ok(ConfirmResult::Cancelled)
                }
                other => panic!("Mock: expected confirm response, got {other:?}"),
            };
        }

        let header_text = format_message_header(self.title.as_deref(), self.shared.header.as_ref());
        if !header_text.is_empty() {
            self.shared.header = Some(Header::Manual(header_text));
        }

        // A confirmation's focus comes from the option order. Do not let a
        // cursor configured on the entry builder override `default_no`.
        self.shared.initial_cursor = None;
        // Confirmations must always be answerable when a controller is in use;
        // the listener is still only started when a controller is detected.
        self.shared.gamepad_navigation = true;

        let options = build_confirm_options(
            self.yes_text,
            self.no_text,
            self.default_no,
            self.back_option,
        );

        // Reuse the padded selection terminal on the entry FzfBuilder by
        // constructing one with the prepared shared config.
        let entry = FzfBuilder {
            shared: self.shared,
        };

        match entry.items(options).padded().select_one()? {
            crate::menu_utils::DialogOutcome::Submitted(option) => Ok(option.result),
            crate::menu_utils::DialogOutcome::Cancelled => Ok(ConfirmResult::Cancelled),
        }
    }
}

fn build_confirm_options(
    yes_text: String,
    no_text: String,
    default_no: bool,
    back_option: bool,
) -> Vec<ConfirmOption> {
    let yes = ConfirmOption::new(yes_text, colors::GREEN, NerdFont::Check, ConfirmResult::Yes);
    let no = ConfirmOption::new(no_text, colors::RED, NerdFont::Cross, ConfirmResult::No);

    let mut options = Vec::with_capacity(2 + usize::from(back_option));
    if default_no {
        options.push(no);
        options.push(yes);
    } else {
        options.push(yes);
        options.push(no);
    }

    if back_option {
        options.push(ConfirmOption::new(
            "Back".to_string(),
            colors::OVERLAY1,
            NerdFont::ArrowLeft,
            ConfirmResult::Cancelled,
        ));
    }

    options
}

// ---------------------------------------------------------------------------
// MessageBuilder
// ---------------------------------------------------------------------------

impl MessageBuilder {
    pub fn message_dialog(self) -> Result<()> {
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            return match resp {
                crate::menu_utils::mock::MockResponse::MessageAck => Ok(()),
                other => panic!("Mock: expected message response, got {other:?}"),
            };
        }

        let ok_text = self.ok_text.clone();
        let title = self.title.clone();

        let mut cmd = base_fzf_command();
        cmd.arg("--layout").arg("reverse");
        cmd.arg("--wrap");
        cmd.arg("--read0");
        cmd.arg("--ansi");
        cmd.arg("--highlight-line");

        cmd.arg("--no-input");
        let header_text = format_message_header(title.as_deref(), self.shared.header.as_ref());
        apply_fzf_command_options(
            &mut cmd,
            &self.shared,
            FzfCommandOptions {
                prompt_suffix: None,
                header: (!header_text.is_empty()).then_some(header_text),
                include_additional_args: true,
                cursor: None,
                responsive_layout: true,
            },
        );

        let ok_styled = format_styled_button(&ok_text, colors::GREEN, NerdFont::Check);
        // Messages must always be dismissible when a controller is in use; the
        // listener is still only started when a controller is detected.
        let output = run_fzf_with_input(cmd, ok_styled.as_bytes(), true)?;

        if fzf_was_cancelled(&output)? {
            return Ok(());
        }

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Free helpers (formerly assoc fns on FzfBuilder)
// ---------------------------------------------------------------------------

fn format_styled_button(text: &str, color: &str, icon: NerdFont) -> String {
    let bg = hex_to_ansi_bg(color);
    let fg = hex_to_ansi_fg(colors::CRUST);
    let reset = "\x1b[49;39m";

    let icon = char::from(icon);
    let display_line = format!("{bg}{fg}   {icon}   {reset}  {text}");

    build_padded_item(&display_line)
}

pub(super) fn format_message_header(title: Option<&str>, message: Option<&Header>) -> String {
    const RESET: &str = "\x1b[0m";
    const SEPARATOR: &str = "───────────────────────────────────";

    let mut lines = Vec::new();

    if let Some(t) = title {
        let mauve = hex_to_ansi_fg(colors::MAUVE);
        let bold = "\x1b[1m";
        lines.push(format!("{bold}{mauve}{t}{RESET}"));

        let surface = hex_to_ansi_fg(colors::SURFACE1);
        lines.push(format!("{surface}{SEPARATOR}{RESET}"));
    }

    if let Some(header) = message {
        let text_color = hex_to_ansi_fg(colors::TEXT);
        let msg_text = header.to_fzf_string();
        let wrap_width = get_terminal_dimensions()
            .map(|(cols, _)| (cols as usize).saturating_sub(10))
            .unwrap_or(60)
            .max(40);
        for wrapped_line in wrap_text(&msg_text, wrap_width) {
            lines.push(format!("{text_color}{wrapped_line}{RESET}"));
        }
        lines.push(String::new());
        lines.push(String::new());
    }

    lines.join("\n")
}

fn wrap_text(text: &str, max_width: usize) -> Vec<String> {
    let mut output_lines = Vec::new();

    for input_line in text.lines() {
        if input_line.is_empty() {
            output_lines.push(String::new());
            continue;
        }

        let mut current_line = String::new();
        for word in input_line.split_whitespace() {
            if current_line.is_empty() {
                current_line = word.to_string();
            } else if current_line.len() + 1 + word.len() <= max_width {
                current_line.push(' ');
                current_line.push_str(word);
            } else {
                output_lines.push(current_line);
                current_line = word.to_string();
            }
        }
        if !current_line.is_empty() {
            output_lines.push(current_line);
        }
    }

    if output_lines.is_empty() {
        output_lines.push(String::new());
    }

    output_lines
}

#[cfg(test)]
mod mock_tests {
    use crate::menu_utils::MockQueue;

    #[test]
    fn test_mock_input_returns_canned_string() {
        let _guard = MockQueue::new().input_string("hello world").guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .prompt("test")
            .input()
            .input_dialog()
            .unwrap();
        assert_eq!(
            result,
            crate::menu_utils::DialogOutcome::Submitted("hello world".to_string())
        );
    }

    #[test]
    fn test_mock_input_preserves_empty_submission() {
        let _guard = MockQueue::new().input_string("").guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .prompt("test")
            .input()
            .input_dialog()
            .unwrap();
        assert_eq!(
            result,
            crate::menu_utils::DialogOutcome::Submitted(String::new())
        );
    }

    #[test]
    fn test_mock_input_preserves_cancellation() {
        let _guard = MockQueue::new().input_cancelled().guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .prompt("test")
            .input()
            .input_dialog()
            .unwrap();
        assert_eq!(result, crate::menu_utils::DialogOutcome::Cancelled);
    }

    #[test]
    fn test_mock_confirm_yes() {
        let _guard = MockQueue::new().confirm_yes().guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .confirm("Continue?")
            .confirm_dialog()
            .unwrap();
        assert_eq!(result, crate::menu_utils::ConfirmResult::Yes);
    }

    #[test]
    fn test_mock_confirm_no() {
        let _guard = MockQueue::new().confirm_no().guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .confirm("Continue?")
            .confirm_dialog()
            .unwrap();
        assert_eq!(result, crate::menu_utils::ConfirmResult::No);
    }

    #[test]
    fn test_mock_confirm_preserves_cancellation() {
        let _guard = MockQueue::new().confirm_cancelled().guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .confirm("Continue?")
            .confirm_dialog()
            .unwrap();
        assert_eq!(result, crate::menu_utils::ConfirmResult::Cancelled);
    }

    #[test]
    fn test_mock_message_ack() {
        let _guard = MockQueue::new().message_ack().guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .message("Hello!")
            .message_dialog();
        assert!(result.is_ok());
    }

    #[test]
    fn test_mock_password() {
        let _guard = MockQueue::new().password("secret123").guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .prompt("Password")
            .password()
            .password_dialog()
            .unwrap();
        match result {
            crate::menu_utils::DialogOutcome::Submitted(s) => assert_eq!(s, "secret123"),
            other => panic!("Expected Submitted, got {other:?}"),
        }
    }

    #[test]
    fn test_mock_password_preserves_cancellation() {
        let _guard = MockQueue::new().password_cancelled().guard();
        let result = crate::menu_utils::FzfWrapper::builder()
            .prompt("Password")
            .password()
            .password_dialog()
            .unwrap();
        assert_eq!(result, crate::menu_utils::DialogOutcome::Cancelled);
    }

    #[test]
    fn fallback_password_label_matrix() {
        use super::fallback_password_label;

        assert_eq!(
            fallback_password_label(Some("P:"), Some("hint")),
            "P: [hint]"
        );
        assert_eq!(fallback_password_label(Some("P:"), None), "P:");
        assert_eq!(fallback_password_label(Some("P:"), Some("")), "P:");
        assert_eq!(fallback_password_label(None, Some("hint")), "[hint]");
        assert_eq!(fallback_password_label(None, None), "Enter password");
    }
}

#[cfg(test)]
mod confirm_tests {
    use super::build_confirm_options;
    use crate::menu_utils::ConfirmResult;

    #[test]
    fn default_confirm_starts_with_yes() {
        let options = build_confirm_options("Yes".into(), "No".into(), false, false);
        assert_eq!(
            options.iter().map(|o| &o.result).collect::<Vec<_>>(),
            vec![&ConfirmResult::Yes, &ConfirmResult::No]
        );
    }

    #[test]
    fn default_no_starts_with_no() {
        let options = build_confirm_options("Yes".into(), "No".into(), true, false);
        assert_eq!(
            options.iter().map(|o| &o.result).collect::<Vec<_>>(),
            vec![&ConfirmResult::No, &ConfirmResult::Yes]
        );
    }

    #[test]
    fn back_option_stays_last() {
        let options = build_confirm_options("Yes".into(), "No".into(), true, true);
        assert_eq!(
            options.iter().map(|o| &o.result).collect::<Vec<_>>(),
            vec![
                &ConfirmResult::No,
                &ConfirmResult::Yes,
                &ConfirmResult::Cancelled
            ]
        );
    }
}
