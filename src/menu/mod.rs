//! Shell-facing menu commands and rendering-host infrastructure.
//!
//! This module owns CLI backend preference resolution and exit-code mapping.
//! Features implemented inside `ins` should normally use either
//! [`crate::menu_utils::FzfWrapper`] for a local TUI or
//! [`client::HostedMenuClient`] for a hosted dialog, rather than calling this
//! command-dispatch layer.

use crate::menu_utils::{
    ConfirmResult, DialogOutcome, FilePickerBuilder, FilePickerScope, FzfWrapper, MenuSelection,
};
use crate::ui::nerd_font::NerdFont;
use anyhow::{Context, Result, anyhow};
use protocol::{ChoiceOptions, InputOptions, SerializableMenuItem};
use std::io::IsTerminal;
use std::path::PathBuf;

mod bindings;
pub mod chord;
pub mod client;
mod commands;
mod fallback;
pub(crate) mod frecency;
pub mod instantmenu;
pub mod processing;
pub mod protocol;
pub mod scratchpad_manager;
pub mod server;
pub mod slide;
pub(crate) mod streaming;
pub(crate) mod terminal;
pub mod tui;
pub(crate) mod wire;
use client::HostedMenuClient;
pub use commands::{MenuCommands, ServerCommands};
use slide::SliderPreset;

/// Menu backend choice for rendering dialogs
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuBackend {
    /// Auto-detect best backend (TUI for interactive terminals, instantmenu for desktop/scripts)
    #[default]
    Auto,
    /// Force native instantmenu X11/Wayland GUI overlay
    #[value(alias = "im", alias = "gui")]
    Instantmenu,
    /// Force in-terminal TUI mode using fzf
    Tui,
    /// Force floating terminal scratchpad server mode
    #[value(alias = "sp")]
    Scratchpad,
}

/// Concrete resolved backend after environment/context inspection
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedBackend {
    Instantmenu,
    Tui,
    Scratchpad,
}

const EXIT_SUCCESS: i32 = 0;
const EXIT_NO_SELECTION: i32 = 1;
const EXIT_ABORTED: i32 = 2;
const EXIT_BACKEND_FAILURE: i32 = 3;

/// Map a dialog outcome onto the CLI's documented exit codes:
/// 0 submitted, 1 cancelled/no selection, 2 aborted (confirm only),
/// 3 renderer/backend failure.
///
/// Handlers for dialogs always use these; server management commands
/// (status/stop) and command-mirroring commands (spin) deliberately keep
/// their own exit semantics instead.
fn finish_dialog<T>(result: Result<DialogOutcome<T>>, renderer: &str, emit: impl FnOnce(T)) -> i32 {
    match result {
        Ok(DialogOutcome::Submitted(value)) => {
            emit(value);
            EXIT_SUCCESS
        }
        Ok(DialogOutcome::Cancelled) => EXIT_NO_SELECTION,
        Err(error) => {
            eprintln!("{renderer} error: {error}");
            EXIT_BACKEND_FAILURE
        }
    }
}

fn finish_confirm(result: Result<ConfirmResult>, renderer: &str) -> i32 {
    match result {
        Ok(ConfirmResult::Yes) => EXIT_SUCCESS,
        Ok(ConfirmResult::No) => EXIT_NO_SELECTION,
        Ok(ConfirmResult::Cancelled) => EXIT_ABORTED,
        Err(error) => {
            eprintln!("{renderer} error: {error}");
            EXIT_BACKEND_FAILURE
        }
    }
}

fn finish_action(result: Result<()>, renderer: &str) -> i32 {
    match result {
        Ok(()) => EXIT_SUCCESS,
        Err(error) => {
            eprintln!("{renderer} error: {error}");
            EXIT_BACKEND_FAILURE
        }
    }
}

impl MenuBackend {
    /// Resolve the backend choice to a concrete backend
    pub fn resolve(self, supports_instantmenu: bool) -> ResolvedBackend {
        match self {
            MenuBackend::Instantmenu => ResolvedBackend::Instantmenu,
            MenuBackend::Tui => ResolvedBackend::Tui,
            MenuBackend::Scratchpad => ResolvedBackend::Scratchpad,
            MenuBackend::Auto => {
                if let Ok(env_backend) = std::env::var("INS_MENU_BACKEND") {
                    match env_backend.to_lowercase().as_str() {
                        "instantmenu" | "im" | "gui" => return ResolvedBackend::Instantmenu,
                        "tui" => return ResolvedBackend::Tui,
                        "scratchpad" | "sp" => return ResolvedBackend::Scratchpad,
                        _ => {}
                    }
                }

                let has_display = std::env::var_os("WAYLAND_DISPLAY").is_some()
                    || std::env::var_os("DISPLAY").is_some();
                let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();

                if has_display && !is_tty && supports_instantmenu {
                    ResolvedBackend::Instantmenu
                } else if has_display && !is_tty {
                    ResolvedBackend::Scratchpad
                } else {
                    ResolvedBackend::Tui
                }
            }
        }
    }
}

/// Handle menu commands for shell scripts
pub async fn handle_menu_command(command: MenuCommands, _debug: bool) -> Result<i32> {
    match command {
        MenuCommands::FallbackWorker {
            request_file,
            response_file,
        } => fallback::run_worker(&request_file, &response_file),
        MenuCommands::All => Err(anyhow!(
            "MenuCommands::All should be dispatched from main.rs"
        )),
        MenuCommands::Confirm {
            ref message,
            backend,
        } => handle_confirm(message, backend),
        MenuCommands::Message {
            ref message,
            ref title,
            backend,
        } => handle_message(message.as_deref(), title.as_deref(), backend),
        MenuCommands::Choice {
            ref bindings,
            ref prompt,
            ref prompt_option,
            ref items,
            allow_multiple,
            ref frecency_cache,
            backend,
        } => handle_choice(
            prompt_option
                .as_deref()
                .or(prompt.as_deref())
                .unwrap_or("Select an item:"),
            items,
            allow_multiple,
            frecency_cache.as_deref(),
            backend,
            bindings,
        ),
        MenuCommands::Chord {
            ref chords,
            stdin,
            backend,
        } => handle_chord(chords, stdin, backend),
        MenuCommands::Slide { spec, backend } => handle_slide(spec, backend),
        MenuCommands::Pick {
            ref start,
            dirs,
            files,
            allow_multiple,
            backend,
        } => handle_pick(start, dirs, files, allow_multiple, backend),
        MenuCommands::Input {
            ref prompt,
            ref placeholder,
            ref initial_text,
            backend,
        } => {
            let mut options = match initial_text {
                Some(text) if !text.is_empty() => InputOptions::text_with_initial(prompt, text),
                _ => InputOptions::text(prompt),
            };
            if let Some(placeholder) = placeholder {
                options = options.with_placeholder(placeholder);
            }
            handle_text_input(options, backend)
        }
        MenuCommands::Password {
            ref prompt,
            ref placeholder,
            backend,
        } => {
            let mut options = InputOptions::password(prompt);
            if let Some(placeholder) = placeholder {
                options = options.with_placeholder(placeholder);
            }
            handle_text_input(options, backend)
        }
        MenuCommands::Status => handle_status(),
        MenuCommands::Show => handle_show(),
        MenuCommands::Checklist {
            ref items,
            ref confirm,
            backend,
        } => handle_checklist(items, confirm, backend),
        MenuCommands::Spin {
            ref message,
            ref command,
            backend,
        } => handle_spin(message, command, backend),
        MenuCommands::Toast {
            ref message,
            duration,
            backend,
        } => handle_toast(message, duration, backend),
        MenuCommands::Server { command } => handle_server_command(command).await,
    }
}

fn handle_confirm(message: &str, backend: MenuBackend) -> Result<i32> {
    let effective_message = if message == "Are you sure?" && !std::io::stdin().is_terminal() {
        use std::io::{self, Read};
        let mut buffer = String::new();
        if io::stdin().read_to_string(&mut buffer).is_ok() && !buffer.trim().is_empty() {
            buffer.trim().to_string()
        } else {
            message.to_string()
        }
    } else {
        message.to_string()
    };

    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => Ok(finish_confirm(
            instantmenu::InstantmenuBackend::confirm(&effective_message),
            "Native dialog",
        )),
        ResolvedBackend::Scratchpad => {
            let dialogs = HostedMenuClient::new();
            Ok(finish_confirm(
                dialogs.confirm(effective_message),
                "Hosted dialog",
            ))
        }
        ResolvedBackend::Tui => Ok(finish_confirm(
            FzfWrapper::confirm(&effective_message),
            "Local TUI",
        )),
    }
}

fn handle_message(message: Option<&str>, title: Option<&str>, backend: MenuBackend) -> Result<i32> {
    let effective_message = match message {
        Some(m) if !m.is_empty() => m.to_string(),
        _ => {
            use std::io::{self, Read};
            let mut buffer = String::new();
            io::stdin().read_to_string(&mut buffer).unwrap_or_default();
            buffer.trim_end_matches('\n').to_string()
        }
    };

    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => Ok(finish_action(
            instantmenu::InstantmenuBackend::message(title, &effective_message),
            "Native dialog",
        )),
        ResolvedBackend::Scratchpad => {
            let client = HostedMenuClient::new();
            Ok(finish_action(
                client.message(title.unwrap_or("Notice").to_string(), effective_message),
                "Hosted dialog",
            ))
        }
        ResolvedBackend::Tui => {
            let mut builder = FzfWrapper::builder().message(&effective_message);
            if let Some(t) = title {
                builder = builder.title(t);
            }
            Ok(finish_action(builder.message_dialog(), "Local TUI"))
        }
    }
}

fn handle_choice(
    prompt: &str,
    items: &str,
    allow_multiple: bool,
    frecency_cache: Option<&str>,
    backend: MenuBackend,
    bindings: &[bindings::Binding],
) -> Result<i32> {
    if !bindings.is_empty() {
        return bindings::handle(
            prompt,
            items,
            allow_multiple,
            frecency_cache,
            backend,
            bindings,
        );
    }
    if let Some(namespace) = frecency_cache {
        frecency::validate_namespace(namespace)?;
    }
    if !items.is_empty() {
        let item_list: Vec<SerializableMenuItem> =
            items.split(' ').map(SerializableMenuItem::plain).collect();
        return handle_choice_buffered(prompt, item_list, allow_multiple, frecency_cache, backend);
    }

    if std::io::stdin().is_terminal() {
        return Err(anyhow!(
            "No items: pipe items via stdin or pass --items \"a b c\""
        ));
    }

    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => {
            let options = ChoiceOptions::new(prompt)
                .multi_select(allow_multiple)
                .with_frecency_cache(frecency_cache.map(ToOwned::to_owned));
            Ok(finish_dialog(
                instantmenu::InstantmenuBackend::choice_from_stdin_streaming(&options),
                "Native dialog",
                |selected| {
                    for item in selected {
                        println!("{item}");
                    }
                },
            ))
        }
        ResolvedBackend::Scratchpad => {
            let client = HostedMenuClient::new();
            Ok(finish_dialog(
                client.choice_from_stdin_streaming(
                    ChoiceOptions::new(prompt)
                        .multi_select(allow_multiple)
                        .with_frecency_cache(frecency_cache.map(ToOwned::to_owned)),
                ),
                "Hosted dialog",
                |selected| {
                    for item in selected.items {
                        println!("{}", item.display_text);
                    }
                },
            ))
        }
        ResolvedBackend::Tui => handle_choice_tui_streaming(prompt, allow_multiple, frecency_cache),
    }
}

/// Buffered fast-path for `handle_choice` when items are already in
/// memory via `--items` (no streaming needed).
fn handle_choice_buffered(
    prompt: &str,
    item_list: Vec<SerializableMenuItem>,
    allow_multiple: bool,
    frecency_cache: Option<&str>,
    backend: MenuBackend,
) -> Result<i32> {
    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => {
            let options = ChoiceOptions::new(prompt)
                .multi_select(allow_multiple)
                .with_frecency_cache(frecency_cache.map(ToOwned::to_owned));
            Ok(finish_dialog(
                instantmenu::InstantmenuBackend::choice(&options, &item_list),
                "Native dialog",
                |selected| {
                    for item in selected {
                        println!("{item}");
                    }
                },
            ))
        }
        ResolvedBackend::Scratchpad => {
            let client = HostedMenuClient::new();
            Ok(finish_dialog(
                client.choice(
                    ChoiceOptions::new(prompt)
                        .multi_select(allow_multiple)
                        .with_frecency_cache(frecency_cache.map(ToOwned::to_owned)),
                    item_list,
                ),
                "Hosted dialog",
                |selected| {
                    for item in selected.items {
                        println!("{}", item.display_text);
                    }
                },
            ))
        }
        ResolvedBackend::Tui => {
            let mut frecency = frecency_cache
                .map(frecency::MenuFrecency::open)
                .transpose()?;
            let item_list = match frecency.as_ref() {
                Some(state) => state.prepare(item_list),
                None => item_list,
            };
            let selection = FzfWrapper::builder()
                .prompt(prompt.to_string())
                .items(item_list);
            let result = if allow_multiple {
                selection.select_many()
            } else {
                selection.select()
            };
            Ok(finish_dialog(
                result.map(|outcome| outcome.map(MenuSelection::into_items)),
                "Local TUI",
                |items| {
                    for item in &items {
                        println!("{}", item.display_text);
                    }
                    if let Some(state) = frecency.as_mut()
                        && let Err(error) = state.record_all(&items)
                    {
                        eprintln!("Warning: {error:#}");
                    }
                },
            ))
        }
    }
}

/// TUI streaming choice: opens fzf immediately and appends stdin lines
/// live via `FzfBuilder::stream`. stdin `EOF` ends the stream
/// but leaves the menu open for selection. The reader may stay blocked
/// on stdin for infinite producers — the short-lived CLI process
/// exiting kills it, so it is detached, not joined.
fn handle_choice_tui_streaming(
    prompt: &str,
    allow_multiple: bool,
    frecency_cache: Option<&str>,
) -> Result<i32> {
    if let Some(namespace) = frecency_cache {
        use std::io::BufRead;
        let items = std::io::BufReader::new(std::io::stdin().lock())
            .lines()
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .map(SerializableMenuItem::plain)
            .collect();
        return handle_choice_buffered(
            prompt,
            items,
            allow_multiple,
            Some(namespace),
            MenuBackend::Tui,
        );
    }
    let rx = streaming::spawn_stdin_item_pump(streaming::StdinItemPumpOptions {
        batched: false,
        skip_when_terminal: false,
    });

    let selection = FzfWrapper::builder().prompt(prompt.to_string()).stream(rx);
    let result = if allow_multiple {
        selection.select_many()
    } else {
        selection.select()
    };
    Ok(finish_dialog(
        result.map(|outcome| outcome.map(MenuSelection::into_items)),
        "Local TUI",
        |items| {
            for item in items {
                println!("{}", item.display_text);
            }
        },
    ))
}

fn handle_chord(chords: &[String], stdin: bool, backend: MenuBackend) -> Result<i32> {
    let mut combined = chords.to_vec();

    if stdin {
        use std::io::{self, Read};

        let mut buffer = String::new();
        io::stdin()
            .read_to_string(&mut buffer)
            .context("Failed to read chords from stdin")?;

        for line in buffer.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                combined.push(trimmed.to_string());
            }
        }
    }

    if combined.is_empty() {
        return Err(anyhow!(
            "Provide at least one chord specification, e.g. `ins menu chord a:Apple b:Banana`.\n{}",
            chord::CHORD_USAGE_HINT
        ));
    }

    match backend.resolve(false) {
        ResolvedBackend::Scratchpad | ResolvedBackend::Instantmenu => {
            let client = HostedMenuClient::new();
            Ok(finish_dialog(
                client.chord(combined),
                "Hosted dialog",
                |sequence| println!("{sequence}"),
            ))
        }
        // Match the dialog exit-code contract (failures exit 3) instead of
        // propagating to the generic top-level error path (exit 1).
        ResolvedBackend::Tui => chord::run_chord_command(&combined)
            .map(|code| match code {
                0 => EXIT_SUCCESS,
                _ => EXIT_NO_SELECTION,
            })
            .or_else(|error| {
                eprintln!("Local TUI error: {error}");
                Ok(EXIT_BACKEND_FAILURE)
            }),
    }
}

/// The user-facing slider spec, before preset defaults are applied.
///
/// Flattened into `MenuCommands::Slide` so the CLI arguments and the slider
/// options are one and the same type (no field-by-field repacking).
#[derive(clap::Args, Debug, Clone)]
pub struct SliderSpec {
    /// Minimum slider value
    #[arg(long, default_value_t = 0)]
    pub min: i64,
    /// Maximum slider value
    #[arg(long, default_value_t = 100)]
    pub max: i64,
    /// Initial slider value
    #[arg(long = "value")]
    pub value: Option<i64>,
    /// Small step increment for h/l and arrow keys
    #[arg(long = "step")]
    pub step: Option<i64>,
    /// Large step increment for j/k and vertical arrows
    #[arg(long = "big-step")]
    pub big_step: Option<i64>,
    /// Optional label displayed above the slider
    #[arg(long)]
    pub label: Option<String>,
    /// Command to execute on value changes (value appended as final arg)
    #[arg(long = "command", value_name = "CMD", num_args = 1..)]
    pub command: Vec<String>,
    /// Use a preconfigured slider preset
    #[arg(long, value_enum)]
    pub preset: Option<SliderPreset>,
}

impl SliderSpec {
    fn apply_preset(mut self) -> Self {
        if let Some(preset_kind) = self.preset {
            let preset_config = preset_kind.config();
            self.min = preset_config.min;
            self.max = preset_config.max;
            self.value = self.value.or(preset_config.value);
            self.step = self.step.or(preset_config.step);
            self.big_step = self.big_step.or(preset_config.big_step);
            self.label = self.label.or(preset_config.label);
            if self.command.is_empty() {
                self.command = preset_config.command;
            }
        }

        self
    }
}

fn handle_slide(spec: SliderSpec, backend: MenuBackend) -> Result<i32> {
    let spec = spec.apply_preset();

    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => Ok(finish_dialog(
            instantmenu::InstantmenuBackend::slide(&spec),
            "Native dialog",
            |value| println!("{value}"),
        )),
        ResolvedBackend::Scratchpad => {
            let request = protocol::SliderRequest {
                min: spec.min,
                max: spec.max,
                value: spec.value,
                step: spec.step,
                big_step: spec.big_step,
                label: spec.label,
                command: spec.command,
            };

            let client = HostedMenuClient::new();
            Ok(finish_dialog(
                client.slide(request),
                "Hosted dialog",
                |value| println!("{value}"),
            ))
        }
        ResolvedBackend::Tui => {
            let request = protocol::SliderRequest {
                min: spec.min,
                max: spec.max,
                value: spec.value,
                step: spec.step,
                big_step: spec.big_step,
                label: spec.label,
                command: spec.command,
            };

            let result = slide::run_slider_command(&request);
            Ok(finish_dialog(result, "Local TUI", |value| {
                println!("{value}")
            }))
        }
    }
}

fn handle_pick(
    start: &Option<String>,
    dirs: bool,
    files: bool,
    allow_multiple: bool,
    backend: MenuBackend,
) -> Result<i32> {
    let scope = match (dirs, files) {
        (true, false) => FilePickerScope::Directories,
        (false, true) => FilePickerScope::Files,
        (true, true) => FilePickerScope::FilesAndDirectories,
        (false, false) => FilePickerScope::Files,
    };

    match backend.resolve(false) {
        ResolvedBackend::Scratchpad | ResolvedBackend::Instantmenu => {
            let client = HostedMenuClient::new();
            Ok(finish_dialog(
                client.file_picker(start.clone(), scope, allow_multiple),
                "Hosted dialog",
                |paths| {
                    for path in paths {
                        println!("{}", path.display());
                    }
                },
            ))
        }
        ResolvedBackend::Tui => {
            let mut builder = FilePickerBuilder::new().scope(scope).multi(allow_multiple);

            if let Some(start_dir) = start.as_ref().filter(|s| !s.is_empty()) {
                builder = builder.start_dir(PathBuf::from(start_dir));
            }

            Ok(finish_dialog(builder.pick(), "Local TUI", |paths| {
                for path in paths {
                    println!("{}", path.display());
                }
            }))
        }
    }
}

fn handle_text_input(options: InputOptions, backend: MenuBackend) -> Result<i32> {
    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => Ok(finish_dialog(
            instantmenu::InstantmenuBackend::input(&options),
            "Native dialog",
            |text| println!("{text}"),
        )),
        ResolvedBackend::Scratchpad => {
            let client = HostedMenuClient::new();
            Ok(finish_dialog(
                client.input(options),
                "Hosted dialog",
                |text| println!("{text}"),
            ))
        }
        ResolvedBackend::Tui => Ok(finish_dialog(
            FzfWrapper::input_with_options(&options),
            "Local TUI",
            |text| println!("{text}"),
        )),
    }
}

fn handle_status() -> Result<i32> {
    // Server management command, not a dialog: keeps its own exit-code
    // semantics (0 running, 1 not running, 2 status query failed) and is
    // deliberately outside the finish_* dialog contract.
    let client = client::HostedMenuClient::new();
    if client.is_fallback() {
        match client.status() {
            Ok(status_info) => {
                client::print_status_info(&status_info);
                println!();
                println!("Fallback mode: interactive dialogs run in transient terminal windows.");
                Ok(0)
            }
            Err(e) => {
                eprintln!("Error getting fallback status: {e}");
                Ok(2)
            }
        }
    } else if client.is_server_running() {
        match client.status() {
            Ok(status_info) => {
                client::print_status_info(&status_info);
                Ok(0)
            }
            Err(e) => {
                eprintln!("Error getting server status: {e}");
                Ok(2)
            }
        }
    } else {
        println!("{} Menu server is not running", NerdFont::Cross);
        println!(
            "  Start the server with: {} menu server launch --inside",
            env!("CARGO_BIN_NAME")
        );
        Ok(1)
    }
}

fn handle_show() -> Result<i32> {
    let client = HostedMenuClient::new();
    Ok(finish_action(client.show(), "Hosted dialog"))
}

fn handle_checklist(items: &str, confirm: &str, backend: MenuBackend) -> Result<i32> {
    let item_list: Vec<String> = if items.is_empty() {
        use std::io::{self, Read};
        let mut buffer = String::new();
        io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|e| anyhow::anyhow!("Failed to read from stdin: {}", e))?;
        buffer.lines().map(|s| s.to_string()).collect()
    } else {
        items.split(' ').map(|s| s.to_string()).collect()
    };

    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => Ok(finish_dialog(
            instantmenu::InstantmenuBackend::checklist(&item_list, confirm),
            "Native dialog",
            |selected| {
                for item in selected {
                    println!("{item}");
                }
            },
        )),
        ResolvedBackend::Scratchpad | ResolvedBackend::Tui => {
            // Checklist actions are a third outcome that DialogOutcome cannot
            // express, so this arm maps ChecklistResult by hand instead of
            // using finish_dialog.
            match FzfWrapper::builder()
                .prompt("Select items")
                .header("Enter on item toggles it | Enter on Continue confirms")
                .initial_index(item_list.len().saturating_sub(1))
                .checklist(confirm)
                .checklist_dialog(item_list)?
            {
                crate::menu_utils::ChecklistResult::Confirmed(selected) => {
                    for item in selected {
                        println!("{}", item);
                    }
                    Ok(0)
                }
                crate::menu_utils::ChecklistResult::Action(action) => {
                    println!("{}", action.text);
                    Ok(0)
                }
                crate::menu_utils::ChecklistResult::Cancelled => Ok(1),
            }
        }
    }
}

fn handle_spin(message: &str, command: &[String], backend: MenuBackend) -> Result<i32> {
    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => instantmenu::InstantmenuBackend::spin(message, command),
        ResolvedBackend::Scratchpad | ResolvedBackend::Tui => {
            // Spin mirrors the child command's exit status instead of the
            // dialog contract; a renderer failure cannot occur here.
            use indicatif::{ProgressBar, ProgressStyle};
            use std::time::Duration;

            let pb = ProgressBar::new_spinner();
            pb.set_style(
                ProgressStyle::default_spinner()
                    .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")
                    .template("{spinner:.green} {msg}")
                    .unwrap_or_else(|_| ProgressStyle::default_spinner()),
            );
            pb.set_message(message.to_string());
            pb.enable_steady_tick(Duration::from_millis(80));

            if command.is_empty() {
                drain_stdin_until_eof();
                pb.finish_and_clear();
                return Ok(0);
            }

            let exit = run_spin_command(command);
            pb.finish_and_clear();
            exit
        }
    }
}

/// Drain our own stdin until EOF. Spinners with no target command stay up
/// until the caller closes the pipe; this consumes it.
pub(crate) fn drain_stdin_until_eof() {
    use std::io::Read;
    let mut stdin = std::io::stdin();
    let mut buf = [0u8; 128];
    while let Ok(n) = stdin.read(&mut buf) {
        if n == 0 {
            break;
        }
    }
}

/// Run the spin target command with inherited stdio and mirror its exit
/// status. Shared by the TUI and instantmenu spin backends.
pub(crate) fn run_spin_command(command: &[String]) -> Result<i32> {
    let status = std::process::Command::new(&command[0])
        .args(&command[1..])
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .status();

    match status {
        Ok(s) => Ok(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("Failed to execute command: {e}");
            Ok(1)
        }
    }
}

fn handle_toast(message: &str, duration: f64, backend: MenuBackend) -> Result<i32> {
    match backend.resolve(true) {
        ResolvedBackend::Instantmenu => Ok(finish_action(
            instantmenu::InstantmenuBackend::toast(message, duration),
            "Native dialog",
        )),
        ResolvedBackend::Scratchpad => {
            let client = HostedMenuClient::new();
            Ok(finish_action(
                client.toast(message.to_string(), duration),
                "Hosted dialog",
            ))
        }
        ResolvedBackend::Tui => {
            eprintln!("{message}");
            Ok(0)
        }
    }
}

/// Handle server commands
pub async fn handle_server_command(command: ServerCommands) -> Result<i32> {
    // Server management command, not a dialog: keeps its own exit-code
    // semantics and is deliberately outside the finish_* dialog contract.
    match command {
        ServerCommands::Launch {
            inside,
            no_scratchpad,
        } => {
            if inside {
                server::run_server_inside(no_scratchpad).await
            } else {
                server::run_server_launch(no_scratchpad).await
            }
        }
        ServerCommands::Stop => {
            let client = client::HostedMenuClient::new();
            match client.stop() {
                Ok(_) => {
                    println!("{} Menu server stopped successfully", NerdFont::Check);
                    Ok(0)
                }
                Err(e) => {
                    let error_msg = e.to_string();
                    if error_msg.contains("Server is not running")
                        || error_msg.contains("Failed to connect")
                        || error_msg.contains("No such file or directory")
                        || error_msg.contains("Received empty response")
                    {
                        println!("{} Menu server is not running", NerdFont::Cross);
                        Ok(1)
                    } else {
                        eprintln!("Error stopping server: {e}");
                        Ok(1)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser, Debug)]
    struct MenuCli {
        #[command(subcommand)]
        command: MenuCommands,
    }

    #[test]
    fn test_menu_backend_cli_parsing() {
        let cli =
            MenuCli::try_parse_from(["ins-menu", "confirm", "--backend", "instantmenu"]).unwrap();
        if let MenuCommands::Confirm { backend, .. } = cli.command {
            assert_eq!(backend, MenuBackend::Instantmenu);
        } else {
            panic!("Expected Confirm command");
        }

        let cli = MenuCli::try_parse_from(["ins-menu", "confirm", "-b", "im"]).unwrap();
        if let MenuCommands::Confirm { backend, .. } = cli.command {
            assert_eq!(backend, MenuBackend::Instantmenu);
        } else {
            panic!("Expected Confirm command");
        }

        let cli = MenuCli::try_parse_from(["ins-menu", "confirm", "-b", "gui"]).unwrap();
        if let MenuCommands::Confirm { backend, .. } = cli.command {
            assert_eq!(backend, MenuBackend::Instantmenu);
        } else {
            panic!("Expected Confirm command");
        }

        let cli = MenuCli::try_parse_from(["ins-menu", "confirm", "-b", "tui"]).unwrap();
        if let MenuCommands::Confirm { backend, .. } = cli.command {
            assert_eq!(backend, MenuBackend::Tui);
        } else {
            panic!("Expected Confirm command");
        }

        let cli = MenuCli::try_parse_from(["ins-menu", "confirm", "-b", "scratchpad"]).unwrap();
        if let MenuCommands::Confirm { backend, .. } = cli.command {
            assert_eq!(backend, MenuBackend::Scratchpad);
        } else {
            panic!("Expected Confirm command");
        }

        let cli = MenuCli::try_parse_from(["ins-menu", "confirm", "-b", "sp"]).unwrap();
        if let MenuCommands::Confirm { backend, .. } = cli.command {
            assert_eq!(backend, MenuBackend::Scratchpad);
        } else {
            panic!("Expected Confirm command");
        }
    }

    #[test]
    fn slider_preset_is_applied_before_backend_dispatch() {
        let cli = MenuCli::try_parse_from([
            "ins-menu",
            "slide",
            "--preset",
            "audio",
            "--step",
            "2",
            "--label",
            "Custom volume",
            "--backend",
            "instantmenu",
        ])
        .unwrap();
        let MenuCommands::Slide { spec, .. } = cli.command else {
            panic!("Expected Slide command");
        };

        let spec = spec.apply_preset();
        assert_eq!(spec.min, 0);
        assert_eq!(spec.max, 100);
        assert_eq!(spec.step, Some(2));
        assert_eq!(spec.big_step, Some(5));
        assert_eq!(spec.label.as_deref(), Some("Custom volume"));
        assert_eq!(spec.command.first().map(String::as_str), Some("sh"));
    }

    #[test]
    fn choice_accepts_positional_and_compatible_prompt_option() {
        let positional = MenuCli::try_parse_from(["ins-menu", "choice", "Pick one"]).unwrap();
        let MenuCommands::Choice {
            prompt,
            prompt_option,
            ..
        } = positional.command
        else {
            panic!("Expected Choice command");
        };
        assert_eq!(prompt.as_deref(), Some("Pick one"));
        assert_eq!(prompt_option, None);

        let compatible =
            MenuCli::try_parse_from(["ins-menu", "choice", "--prompt", "Pick another"]).unwrap();
        let MenuCommands::Choice {
            prompt,
            prompt_option,
            ..
        } = compatible.command
        else {
            panic!("Expected Choice command");
        };
        assert_eq!(prompt, None);
        assert_eq!(prompt_option.as_deref(), Some("Pick another"));
    }

    #[test]
    fn choice_accepts_frecency_namespace() {
        let cli =
            MenuCli::try_parse_from(["ins-menu", "choice", "--frecency-cache", "launch"]).unwrap();
        let MenuCommands::Choice { frecency_cache, .. } = cli.command else {
            panic!("Expected Choice command");
        };
        assert_eq!(frecency_cache.as_deref(), Some("launch"));
    }

    #[test]
    fn test_menu_spin_cli_parsing() {
        let cli = MenuCli::try_parse_from([
            "ins-menu",
            "spin",
            "-m",
            "Testing connection...",
            "--",
            "sleep",
            "1",
        ])
        .unwrap();
        if let MenuCommands::Spin {
            message,
            command,
            backend,
        } = cli.command
        {
            assert_eq!(message, "Testing connection...");
            assert_eq!(command, vec!["sleep", "1"]);
            assert_eq!(backend, MenuBackend::Auto);
        } else {
            panic!("Expected Spin command");
        }
    }

    #[test]
    fn test_menu_toast_cli_parsing() {
        let cli =
            MenuCli::try_parse_from(["ins-menu", "toast", "-t", "5.0", "Copied to clipboard"])
                .unwrap();
        if let MenuCommands::Toast {
            message,
            duration,
            backend,
        } = cli.command
        {
            assert_eq!(message, "Copied to clipboard");
            assert_eq!(duration, 5.0);
            assert_eq!(backend, MenuBackend::Auto);
        } else {
            panic!("Expected Toast command");
        }
    }

    #[test]
    fn test_menu_backend_resolution() {
        assert_eq!(
            MenuBackend::Instantmenu.resolve(true),
            ResolvedBackend::Instantmenu
        );
        assert_eq!(MenuBackend::Tui.resolve(true), ResolvedBackend::Tui);
        assert_eq!(
            MenuBackend::Scratchpad.resolve(true),
            ResolvedBackend::Scratchpad
        );
    }

    #[test]
    fn test_choice_and_pick_allow_multiple_flag() {
        let choice_allow_multiple =
            MenuCli::try_parse_from(["ins-menu", "choice", "--allow-multiple", "--items", "a b c"])
                .unwrap();
        let MenuCommands::Choice { allow_multiple, .. } = choice_allow_multiple.command else {
            panic!("Expected Choice command");
        };
        assert!(allow_multiple);

        let choice_multi_alias =
            MenuCli::try_parse_from(["ins-menu", "choice", "--multi", "--items", "a b c"]).unwrap();
        let MenuCommands::Choice { allow_multiple, .. } = choice_multi_alias.command else {
            panic!("Expected Choice command");
        };
        assert!(allow_multiple);

        let pick_allow_multiple =
            MenuCli::try_parse_from(["ins-menu", "pick", "--allow-multiple"]).unwrap();
        let MenuCommands::Pick { allow_multiple, .. } = pick_allow_multiple.command else {
            panic!("Expected Pick command");
        };
        assert!(allow_multiple);

        let pick_multi_alias = MenuCli::try_parse_from(["ins-menu", "pick", "--multi"]).unwrap();
        let MenuCommands::Pick { allow_multiple, .. } = pick_multi_alias.command else {
            panic!("Expected Pick command");
        };
        assert!(allow_multiple);
    }

    #[test]
    fn input_accepts_placeholder_and_initial_text() {
        let cli = MenuCli::try_parse_from([
            "ins-menu",
            "input",
            "Edit:",
            "--placeholder",
            "hint",
            "--initial-text",
            "prefill",
        ])
        .unwrap();
        let MenuCommands::Input {
            prompt,
            placeholder,
            initial_text,
            ..
        } = cli.command
        else {
            panic!("Expected Input command");
        };
        assert_eq!(prompt, "Edit:");
        assert_eq!(placeholder.as_deref(), Some("hint"));
        assert_eq!(initial_text.as_deref(), Some("prefill"));
    }

    #[test]
    fn password_accepts_placeholder_but_no_initial_text() {
        let cli =
            MenuCli::try_parse_from(["ins-menu", "password", "--placeholder", "hint"]).unwrap();
        let MenuCommands::Password {
            prompt,
            placeholder,
            ..
        } = cli.command
        else {
            panic!("Expected Password command");
        };
        assert_eq!(prompt, "Enter password:");
        assert_eq!(placeholder.as_deref(), Some("hint"));

        assert!(MenuCli::try_parse_from(["ins-menu", "password", "--initial-text", "x"]).is_err());
    }
}
