//! FZF wrapper and selection logic

use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose};
use crossbeam_channel::{Receiver, TryRecvError, bounded, select};
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use super::builder::SharedConfig;
use super::handoff::Restore;
use super::preview::MixedPreviewContent;
use super::preview::PreviewStrategy;
use super::preview::PreviewUtils;
use super::types::ItemDisplayData;
use super::types::*;
use super::utils::{base_fzf_command, handle_old_fzf_error, log_fzf_failure};
use crate::menu_utils::process::{TrackedChild, tracked_spawn};
use crate::ui::nerd_font::NerdFont;

/// Classify fzf's process status without conflating cancellation and failure.
///
/// Exit 1 means "no match" and is interpreted by each caller from stdout.
/// Exit 130/143 represents an interrupted interaction. Every other non-zero
/// status is an operational failure.
pub(crate) fn fzf_was_cancelled(result: &std::process::Output) -> Result<bool> {
    match result.status.code() {
        Some(0 | 1) => Ok(false),
        Some(130 | 143) => Ok(true),
        code => {
            handle_old_fzf_error(&result.stderr);
            if crate::ui::is_debug_enabled() {
                log_fzf_failure(&result.stderr, code, |code, message| {
                    crate::ui::emit(crate::ui::Level::Debug, code, message, None);
                });
            }
            let stderr = String::from_utf8_lossy(&result.stderr);
            let detail = stderr.trim();
            if detail.is_empty() {
                Err(anyhow!("fzf exited with status {}", result.status))
            } else {
                Err(anyhow!(
                    "fzf exited with status {}: {detail}",
                    result.status
                ))
            }
        }
    }
}

// ============================================================================
// Helper functions for FzfWrapper::select
// ============================================================================

/// Build a lookup map from fzf_key to item, and collect display lines with keys and search keywords.
/// All items (including non-selectable separators) are included in item_map so that
/// `parse_fzf_output` can return them — callers like `select_menu` handle separator
/// selections by re-launching the menu.
fn build_item_map<T: FzfSelectable + Clone>(
    items: &[T],
) -> (HashMap<String, T>, Vec<ItemDisplayData>) {
    let mut item_map: HashMap<String, T> = HashMap::new();
    let mut display_data = Vec::new();

    for item in items {
        let display_text = item.fzf_display_text();
        let key = item.fzf_key();
        let keywords = item.fzf_search_keywords().join(" ");
        let is_selectable = item.fzf_is_selectable();
        display_data.push(ItemDisplayData {
            display_text,
            key: key.clone(),
            keywords,
            is_selectable,
        });
        item_map.insert(key, item.clone());
    }

    (item_map, display_data)
}

/// Calculate the initial cursor position based on configuration.
fn calculate_cursor_position(
    initial_cursor: &Option<InitialCursor>,
    item_count: usize,
) -> Option<usize> {
    match initial_cursor {
        Some(InitialCursor::Index(index)) if item_count > 0 => Some((*index).min(item_count - 1)),
        _ => None,
    }
}

/// Calculate cursor position for separator mode, ensuring it never lands on a separator.
fn calculate_separator_aware_cursor(
    initial_cursor: &Option<InitialCursor>,
    display_data: &[ItemDisplayData],
) -> Option<usize> {
    if display_data.is_empty() {
        return None;
    }

    let requested = match initial_cursor {
        Some(InitialCursor::Index(index)) => Some((*index).min(display_data.len() - 1)),
        _ => None,
    };

    let pos = requested.unwrap_or(0);

    // If the requested position is selectable, use it
    if display_data[pos].is_selectable {
        return Some(pos);
    }

    // Search forward for the nearest selectable item
    if let Some(fwd) = display_data[pos..].iter().position(|d| d.is_selectable) {
        return Some(pos + fwd);
    }

    // Search backward
    display_data[..pos].iter().rposition(|d| d.is_selectable)
}

/// Configure fzf for separator mode: raw mode + match-based navigation.
///
/// Raw mode keeps non-matching separator rows visible, which is what makes
/// section headings work. While the user types, raw mode is disabled so
/// ordinary filtering hides separators and shows only matches; clearing the
/// query restores the marker and brings the separators back.
///
/// Best suited for menus where visual grouping aids discoverability. The
/// dynamic raw toggle keeps search usable in longer lists.
pub(super) fn configure_separator_mode(cmd: &mut Command, reset_cursor_on_result: bool) {
    cmd.arg("--raw");
    cmd.arg("--layout=reverse");
    cmd.arg(format!("--query={SELECTABLE_MARKER}"));
    cmd.arg("--gutter-raw= ");
    let mut binds = vec![
        "up:up-match",
        "down:down-match",
        "ctrl-p:up-match",
        "ctrl-n:down-match",
        "ctrl-k:up-match",
        "ctrl-j:down-match",
    ];
    if reset_cursor_on_result {
        // Static menus want the first selectable row focused on every result
        // update. Live menus reload rows while the user is browsing, so this
        // would reset their cursor instead.
        binds.push("result:best");
    }
    cmd.arg("--bind").arg(binds.join(","));
    cmd.arg("--bind").arg(format!(
        "change:transform:case {{q}} in \
         '{marker}') echo enable-raw ;; \
         '{marker}'*) echo disable-raw ;; \
         '') echo 'change-query({marker})+enable-raw' ;; \
         *) echo disable-raw ;; esac",
        marker = SELECTABLE_MARKER
    ));
}

/// Configure fzf preview and build input text based on the preview strategy.
/// Always includes the fzf_key in field 3 so we can reliably match items.
/// Search keywords are stored in field 2 for fuzzy matching.
///
/// NOTE: In practice, additional keywords only match if they are part of the
/// *visible* line. To keep them searchable without showing them, we append
/// "shadow keywords" to the display text after a large padding block so they
/// sit off-screen. This is intentionally hacky, but it is the only reliable
/// way to keep keyword matching working across fzf versions. The padding is
/// only applied when keywords exist.
/// Zero-width character used to mark selectable items in raw/separator mode.
/// Selectable items contain this in their display text so they match the
/// pre-set query, while separators do not and are therefore "non-matching"
/// (dimmed, skipped by up-match/down-match navigation).
const SELECTABLE_MARKER: &str = "\u{2060}";

struct FzfLineContext {
    separator_mode: bool,
}

fn format_fzf_line(
    display: &str,
    key: &str,
    keywords: &str,
    extra_fields: &[&str],
    ctx: &FzfLineContext,
    is_selectable: bool,
) -> String {
    // Shadow keywords: keep them in the visible line but push them off-screen.
    // Only apply the padding when keywords exist.
    const HIDDEN_PADDING: &str = "                                                                                                    ";

    let mut display_with_shadow = if keywords.is_empty() {
        display.to_string()
    } else {
        format!("{display}{HIDDEN_PADDING}{keywords}")
    };

    if ctx.separator_mode && is_selectable {
        display_with_shadow = format!("{SELECTABLE_MARKER}{display_with_shadow}");
    }

    let mut fields = Vec::with_capacity(3 + extra_fields.len());
    fields.push(display_with_shadow);
    fields.push(keywords.to_string());
    fields.push(key.to_string());
    for field in extra_fields {
        fields.push((*field).to_string());
    }
    fields.join("\x1f")
}

pub(crate) fn configure_preview_and_input(
    cmd: &mut Command,
    strategy: PreviewStrategy,
    display_data: &[ItemDisplayData],
    separator_mode: bool,
) -> String {
    // Check if any item has keywords
    let has_keywords = display_data.iter().any(|d| !d.keywords.is_empty());

    // Always hide extra fields (keywords, key, preview data) from display.
    // Field 1 remains the visible label (and contains any shadow keywords).
    cmd.arg("--delimiter=\x1f").arg("--with-nth=1");
    if has_keywords {
        cmd.arg("--no-hscroll");
    }

    let ctx = FzfLineContext { separator_mode };
    let fmt =
        |display_text: &str, key: &str, keywords: &str, is_selectable: bool, extra: &[&str]| {
            format_fzf_line(display_text, key, keywords, extra, &ctx, is_selectable)
        };

    match strategy {
        PreviewStrategy::None => display_data
            .iter()
            .map(|d| fmt(&d.display_text, &d.key, &d.keywords, d.is_selectable, &[]))
            .collect::<Vec<_>>()
            .join("\n"),
        PreviewStrategy::Command(command) => {
            let encoded = general_purpose::STANDARD.encode(command.as_bytes());
            cmd.arg("--preview").arg(format!(
                "key=$(echo {{}} | cut -d'\x1f' -f3); printf '%s' '{encoded}' | base64 -d | bash -s -- \"$key\""
            ));

            display_data
                .iter()
                .map(|d| fmt(&d.display_text, &d.key, &d.keywords, d.is_selectable, &[]))
                .collect::<Vec<_>>()
                .join("\n")
        }
        PreviewStrategy::CommandPerItem(command_map) => {
            cmd.arg("--preview")
                .arg("key=$(echo {} | cut -d'\x1f' -f3); echo {} | cut -d'\x1f' -f4 | base64 -d | bash -s -- \"$key\"");

            display_data
                .iter()
                .map(|d| {
                    let command = command_map.get(&d.key).cloned().unwrap_or_default();
                    let encoded = general_purpose::STANDARD.encode(command.as_bytes());
                    fmt(
                        &d.display_text,
                        &d.key,
                        &d.keywords,
                        d.is_selectable,
                        &[&encoded],
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        PreviewStrategy::Text(preview_map) => {
            cmd.arg("--preview")
                .arg("echo {} | cut -d'\x1f' -f4 | base64 -d");

            display_data
                .iter()
                .map(|d| {
                    let preview = preview_map.get(&d.key).cloned().unwrap_or_default();
                    let encoded = general_purpose::STANDARD.encode(preview.as_bytes());
                    fmt(
                        &d.display_text,
                        &d.key,
                        &d.keywords,
                        d.is_selectable,
                        &[&encoded],
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        PreviewStrategy::Mixed(mixed_map) => {
            cmd.arg("--preview").arg(
                "type=$(echo {} | cut -d'\x1f' -f4); content=$(echo {} | cut -d'\x1f' -f5 | base64 -d); \
                 key=$(echo {} | cut -d'\x1f' -f3); \
                 if [ \"$type\" = 'C' ]; then echo \"$content\" | bash -s -- \"$key\"; else echo \"$content\"; fi",
            );

            display_data
                .iter()
                .map(|d| {
                    let (type_marker, content) = match mixed_map.get(&d.key) {
                        Some(MixedPreviewContent::Text(text)) => ("T", text.clone()),
                        Some(MixedPreviewContent::Command(cmd)) => ("C", cmd.clone()),
                        None => ("T", String::new()),
                    };
                    let encoded = general_purpose::STANDARD.encode(content.as_bytes());
                    fmt(
                        &d.display_text,
                        &d.key,
                        &d.keywords,
                        d.is_selectable,
                        &[type_marker, &encoded],
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}

/// Apply the standard arguments shared by every compact selection source.
pub(super) fn configure_menu_args<A>(
    cmd: &mut Command,
    shared: &SharedConfig,
    keybinds: &[MenuKeybind<A>],
    allow_multiple: bool,
    has_preview: bool,
) {
    cmd.arg("--ansi"); // Enable ANSI color interpretation in display text
    cmd.arg("--tiebreak=index");
    if let Some(query) = &shared.initial_query {
        cmd.arg("--query").arg(query);
    }

    if allow_multiple {
        cmd.arg("--multi");
    }
    if let Some(prompt) = &shared.prompt {
        cmd.arg("--prompt").arg(format!("{prompt} > "));
    }
    let header_text = shared.header_with_hints(keybinds);
    if let Some(header_text) = header_text {
        cmd.arg("--header").arg(header_text);
    }
    super::preview::configure_controls(cmd, has_preview);
    super::keybind::configure_command(cmd, keybinds);
}

/// Apply caller-provided arguments, initial positioning, and terminal-aware
/// layout consistently across static and streaming menus.
pub(super) fn configure_wrapper_tail(
    cmd: &mut Command,
    shared: &SharedConfig,
    cursor_position: Option<usize>,
) {
    for arg in shared.args() {
        cmd.arg(arg);
    }
    if let Some(position) = cursor_position {
        cmd.arg("--bind").arg(format!("load:pos({})", position + 1));
    }
    if shared.responsive_layout {
        let layout = super::utils::get_responsive_layout();
        cmd.arg(layout.preview_window);
        cmd.arg("--margin").arg(layout.margin);
    }
}

/// Force every item's preview through the `Mixed` strategy so items
/// streamed in later can carry either text or command previews.
fn force_mixed_preview_strategy<T: FzfSelectable>(items: &[T]) -> PreviewStrategy {
    PreviewUtils::force_mixed_preview_strategy(items)
}

fn format_stream_row(item: &impl FzfSelectable, key: &str, separator_mode: bool) -> String {
    format_mixed_row(item, key, separator_mode, &[])
}

pub(super) fn format_mixed_row(
    item: &impl FzfSelectable,
    key: &str,
    separator_mode: bool,
    extra_fields: &[&str],
) -> String {
    let (marker, content) = match item.fzf_preview() {
        FzfPreview::Text(text) => ("T", text),
        FzfPreview::Command(command) => ("C", command),
        FzfPreview::None => ("T", String::new()),
    };
    let encoded = general_purpose::STANDARD.encode(content.as_bytes());
    let mut fields = vec![marker, &encoded];
    fields.extend_from_slice(extra_fields);
    let display = item
        .fzf_display_text()
        .replace(['\r', '\n', '\x1f', '\0'], " ");
    let keywords = item
        .fzf_search_keywords()
        .join(" ")
        .replace(['\r', '\n', '\x1f', '\0'], " ");
    format_fzf_line(
        &display,
        key,
        &keywords,
        &fields,
        &FzfLineContext { separator_mode },
        item.fzf_is_selectable(),
    )
}

/// Spawn fzf with piped stdio, registered with the menu server for
/// cancellation when the scratchpad becomes invisible. The returned
/// [`TrackedChild`] unregisters (and kills, if still running) on drop, so
/// error paths cannot leak a stale PID registration.
pub(super) fn spawn_menu_child(cmd: &mut Command) -> Result<TrackedChild> {
    spawn_menu_child_with_stderr(cmd, Stdio::piped())
}

pub(super) fn spawn_menu_child_with_stderr(
    cmd: &mut Command,
    stderr: Stdio,
) -> Result<TrackedChild> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr);
    tracked_spawn(cmd).context("Failed to start fzf; ensure fzf is installed and available in PATH")
}

/// A renderer may exit before it reads stdin. Collect its status and stderr
/// in that case instead of reporting only the broken pipe.
pub(super) fn write_menu_input(write: impl FnOnce() -> std::io::Result<()>) -> Result<bool> {
    match write() {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn run_fzf_with_input<A>(
    cmd: Command,
    input: &[u8],
    navigation: bool,
    keybinds: &[MenuKeybind<A>],
    action: fn(usize) -> String,
) -> Result<std::process::Output> {
    super::gamepad::run(cmd, navigation, keybinds, action, |cmd| {
        let mut child = spawn_menu_child(cmd)?;
        if let Some(stdin) = child.inner_mut().stdin.as_mut() {
            write_menu_input(|| stdin.write_all(input))?;
        }
        finish_menu_child(child)
    })
}

/// Wait for fzf to exit, release its registration, and map wait failures
/// through the standard fzf error handling.
pub(super) fn finish_menu_child(child: TrackedChild) -> Result<std::process::Output> {
    child.finish_with_output().map_err(|e| {
        if let Some(io_error) = e.downcast_ref::<std::io::Error>() {
            super::utils::handle_fzf_spawn_error(io_error);
        }
        anyhow!("fzf execution failed: {e}")
    })
}

struct ParsedSelectionRows<A> {
    rows: Vec<String>,
    action: Option<A>,
}

/// Peel the renderer-independent action envelope from fzf's line output.
///
/// A leading action token is emitted by `print(token)+accept`. An action may
/// have no following row when it is invoked against an empty filtered list.
fn parse_selection_rows<A: Clone>(
    result: std::process::Output,
    keybinds: &[MenuKeybind<A>],
    row_delimiter: char,
) -> Result<DialogOutcome<ParsedSelectionRows<A>>> {
    if fzf_was_cancelled(&result)? {
        return Ok(DialogOutcome::Cancelled);
    }

    let stdout = String::from_utf8_lossy(&result.stdout);
    let mut lines = stdout
        .trim_end()
        .split('\n')
        .filter(|line| !line.is_empty())
        .peekable();

    let action = if !keybinds.is_empty()
        && lines
            .peek()
            .is_some_and(|line| !line.contains(row_delimiter))
    {
        lines
            .next()
            .map(|token| super::keybind::resolve_action(token, keybinds))
            .transpose()?
    } else {
        None
    };
    let rows = lines.map(str::to_owned).collect::<Vec<_>>();

    if action.is_none() && rows.is_empty() {
        return Ok(DialogOutcome::Cancelled);
    }

    Ok(DialogOutcome::Submitted(ParsedSelectionRows {
        rows,
        action,
    }))
}

/// Parse compact rows and resolve their stable item keys.
fn parse_fzf_output<T: Clone, A: Clone>(
    result: std::process::Output,
    item_map: &HashMap<String, T>,
    keybinds: &[MenuKeybind<A>],
) -> Result<DialogOutcome<MenuSelection<T, A>>> {
    resolve_fzf_output(result, item_map, keybinds, 2)
}

pub(super) fn resolve_fzf_output<T: Clone, A: Clone>(
    result: std::process::Output,
    item_map: &HashMap<String, T>,
    keybinds: &[MenuKeybind<A>],
    key_field: usize,
) -> Result<DialogOutcome<MenuSelection<T, A>>> {
    let parsed = match parse_selection_rows(result, keybinds, '\x1f')? {
        DialogOutcome::Submitted(parsed) => parsed,
        DialogOutcome::Cancelled => return Ok(DialogOutcome::Cancelled),
    };
    let items = parsed
        .rows
        .iter()
        .map(|line| {
            let key = line
                .split('\x1f')
                .nth(key_field)
                .ok_or_else(|| anyhow!("fzf returned a selection without an item key"))?;
            item_map
                .get(key)
                .cloned()
                .ok_or_else(|| anyhow!("fzf returned unknown item key {key:?}"))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(DialogOutcome::Submitted(MenuSelection {
        items,
        action: parsed.action,
    }))
}

fn parse_encoded_streaming_output<T: DeserializeOwned, A: Clone>(
    result: std::process::Output,
    keybinds: &[MenuKeybind<A>],
) -> Result<DialogOutcome<MenuSelection<DecodedStreamingMenuItem<T>, A>>> {
    let parsed = match parse_selection_rows(result, keybinds, '\t')? {
        DialogOutcome::Submitted(parsed) => parsed,
        DialogOutcome::Cancelled => return Ok(DialogOutcome::Cancelled),
    };
    let items = parsed
        .rows
        .iter()
        .map(|row| DecodedStreamingMenuItem::decode(row))
        .collect::<Result<Vec<_>>>()?;
    Ok(DialogOutcome::Submitted(MenuSelection {
        items,
        action: parsed.action,
    }))
}

/// Convenience entry points for constructing in-process dialogs.
pub struct FzfWrapper;

impl FzfWrapper {
    pub fn builder() -> super::builder::FzfBuilder {
        super::builder::FzfBuilder::new()
    }

    /// Build a selection menu with the standard instantCLI theme, search
    /// prompt, and responsive preview layout.
    pub fn menu() -> super::builder::FzfBuilder {
        Self::builder()
            .prompt(format!("{} ", char::from(NerdFont::Search)))
            // The empty default header intentionally renders as vertical
            // breathing room between the query line and the first row.
            .header(Header::default(""))
            .responsive_layout()
    }

    pub(crate) fn run_items<T: FzfSelectable + Clone, A: Clone>(
        shared: SharedConfig,
        items: Vec<T>,
        keybinds: &[MenuKeybind<A>],
        allow_multiple: bool,
    ) -> Result<DialogOutcome<MenuSelection<T, A>>> {
        super::keybind::validate(keybinds)?;
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            return Ok(crate::menu_utils::mock::resolve_selection(
                resp, items, keybinds,
            ));
        }
        if items.is_empty() && keybinds.is_empty() {
            return Ok(DialogOutcome::Cancelled);
        }

        // Build item lookup map (keyed by fzf_key) and display data with search keywords
        let (item_map, display_data) = build_item_map(&items);

        // Detect separator mode: any non-selectable items present
        let separator_mode = display_data.iter().any(|d| !d.is_selectable);

        // Calculate initial cursor position, adjusting for separators
        let cursor_position = if separator_mode {
            calculate_separator_aware_cursor(&shared.initial_cursor, &display_data)
        } else {
            calculate_cursor_position(&shared.initial_cursor, display_data.len())
        };

        // Analyze preview strategy and build input text
        let preview_strategy = PreviewUtils::analyze_preview_strategy(&items)?;

        // Configure fzf command
        let mut cmd = base_fzf_command();
        configure_menu_args(
            &mut cmd,
            &shared,
            keybinds,
            allow_multiple,
            !matches!(preview_strategy, PreviewStrategy::None),
        );

        // Build input text and configure preview
        let input_text =
            configure_preview_and_input(&mut cmd, preview_strategy, &display_data, separator_mode);

        // Enable raw mode with separator-skipping navigation
        if separator_mode {
            configure_separator_mode(&mut cmd, true);
        }
        // User arguments and responsive settings intentionally come last so
        // callers can tune defaults while layout retains final authority.
        configure_wrapper_tail(&mut cmd, &shared, cursor_position);

        // Execute fzf
        let output = run_fzf_with_input(
            cmd,
            input_text.as_bytes(),
            shared.gamepad_navigation,
            keybinds,
            super::keybind::compact_action,
        )?;

        // Parse output and map back to items
        parse_fzf_output(output, &item_map, keybinds)
    }

    pub(crate) fn run_command<T, A: Clone, C>(
        shared: SharedConfig,
        producer: C,
        initial_input: &str,
        keybinds: &[MenuKeybind<A>],
        allow_multiple: bool,
    ) -> Result<DialogOutcome<MenuSelection<DecodedStreamingMenuItem<T>, A>>>
    where
        T: DeserializeOwned,
        C: Into<StreamingCommand>,
    {
        super::keybind::validate(keybinds)?;
        let output = Self::execute_streaming_command(
            shared,
            producer,
            initial_input,
            keybinds,
            allow_multiple,
            &[
                "--delimiter",
                "\t",
                "--with-nth",
                "3",
                "--preview",
                streaming_preview_command(),
            ],
        )?;
        parse_encoded_streaming_output(output, keybinds)
    }

    fn execute_streaming_command<A, C>(
        shared: SharedConfig,
        producer: C,
        initial_input: &str,
        keybinds: &[MenuKeybind<A>],
        allow_multiple: bool,
        base_args: &[&str],
    ) -> Result<std::process::Output>
    where
        C: Into<StreamingCommand>,
    {
        let mut fzf = base_fzf_command();
        configure_menu_args(&mut fzf, &shared, keybinds, allow_multiple, true);
        fzf.args(base_args);
        let cursor_position = shared
            .initial_cursor
            .as_ref()
            .map(|InitialCursor::Index(index)| *index);
        configure_wrapper_tail(&mut fzf, &shared, cursor_position);
        let restore = shared
            .handoff
            .as_ref()
            .and_then(|handoff| handoff.configure(&mut fzf, 2));

        let mut producer = producer.into().into_command();
        producer
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        super::gamepad::run(
            fzf,
            shared.gamepad_navigation,
            keybinds,
            super::keybind::compact_action,
            |cmd| Self::run_command_attempt(cmd, &mut producer, initial_input, restore.cloned()),
        )
    }

    fn run_command_attempt(
        cmd: &mut Command,
        producer: &mut Command,
        initial_input: &str,
        mut restore: Option<Restore>,
    ) -> Result<std::process::Output> {
        let mut fzf_child = spawn_menu_child(cmd)?;
        let mut producer_child = producer
            .spawn()
            // Dropping `fzf_child` kills fzf and releases its registration.
            .map_err(|error| anyhow!(error))?;
        let Some(mut producer_stdout) = producer_child.stdout.take() else {
            let _ = producer_child.kill();
            let _ = producer_child.wait();
            return Err(anyhow!("Failed to capture streaming producer stdout"));
        };
        let Some(mut fzf_stdin) = fzf_child.inner_mut().stdin.take() else {
            let _ = producer_child.kill();
            let _ = producer_child.wait();
            return Err(anyhow!("Failed to capture fzf stdin"));
        };
        let initial = initial_input.to_string();
        let restoring = restore.is_some();

        let pump = thread::spawn(move || -> Result<()> {
            if let Some(restore) = &mut restore {
                for line in initial.lines() {
                    restore.record_row(line.split('\t').nth(1).unwrap_or_default());
                }
            }
            if !initial.is_empty()
                && !write_menu_input(|| {
                    fzf_stdin.write_all(initial.as_bytes())?;
                    if !initial.ends_with('\n') {
                        fzf_stdin.write_all(b"\n")?;
                    }
                    fzf_stdin.flush()
                })?
            {
                return Ok(());
            }

            let mut reader = BufReader::new(&mut producer_stdout);
            let mut line = String::new();
            loop {
                line.clear();
                let bytes = reader.read_line(&mut line)?;
                if bytes == 0 {
                    break;
                }
                if let Some(restore) = &mut restore {
                    restore.record_row(line.split('\t').nth(1).unwrap_or_default());
                }

                if !write_menu_input(|| fzf_stdin.write_all(line.as_bytes()))? {
                    return Ok(());
                }
            }

            if let Some(restore) = restore {
                restore.prepare()?;
            }
            Ok(())
        });

        let result = finish_menu_child(fzf_child);
        let _ = producer_child.kill();
        let _ = producer_child.wait();
        let pumped = pump.join();
        if restoring && result.is_ok() {
            pumped.map_err(|_| anyhow!("fzf input pump panicked"))??;
        }
        result
    }

    /// Run a typed channel source, appending further items while the menu is
    /// open.
    ///
    /// `initial_items` are shown immediately; additional items are pulled
    /// from `late_items` and appended live until the channel closes. The
    /// preview strategy is forced to `Mixed` because the preview kind of
    /// late items is not known when fzf is spawned.
    pub(crate) fn run_stream<'a, T: FzfSelectable + Clone + Send + 'static, A: Clone>(
        shared: SharedConfig,
        initial_items: Vec<T>,
        late_items: Receiver<T>,
        keybinds: &[MenuKeybind<A>],
        allow_multiple: bool,
        mut on_ready: Option<Box<dyn FnOnce() -> Result<()> + 'a>>,
    ) -> Result<DialogOutcome<MenuSelection<T, A>>> {
        super::keybind::validate(keybinds)?;
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            if let Some(on_ready) = on_ready {
                on_ready()?;
            }
            let mut items = initial_items;
            while let Ok(item) = late_items.try_recv() {
                items.push(item);
            }
            return Ok(crate::menu_utils::mock::resolve_selection(
                resp, items, keybinds,
            ));
        }

        let (item_map, display_data) = build_item_map(&initial_items);
        let separator_mode = display_data.iter().any(|d| !d.is_selectable);
        let cursor_position = if separator_mode {
            calculate_separator_aware_cursor(&shared.initial_cursor, &display_data)
        } else {
            calculate_cursor_position(&shared.initial_cursor, display_data.len())
        };
        let preview_strategy = force_mixed_preview_strategy(&initial_items);

        // Configure fzf command
        let mut cmd = base_fzf_command();
        configure_menu_args(&mut cmd, &shared, keybinds, allow_multiple, true);
        let input_text =
            configure_preview_and_input(&mut cmd, preview_strategy, &display_data, separator_mode);

        if separator_mode {
            configure_separator_mode(&mut cmd, true);
        }
        configure_wrapper_tail(&mut cmd, &shared, cursor_position);

        let item_map = Arc::new(Mutex::new(item_map));
        let run = |cmd: &mut Command| {
            let mut child = spawn_menu_child(cmd)?;

            let mut stdin = child
                .inner_mut()
                .stdin
                .take()
                .ok_or_else(|| anyhow!("Failed to capture fzf stdin"))?;
            // `input_text` is newline-joined without a trailing newline, but the
            // pump below appends complete lines. Terminate the initial block so
            // the first streamed item cannot glue onto the last initial row.
            let input_open = write_menu_input(|| {
                if !input_text.is_empty() {
                    stdin.write_all(input_text.as_bytes())?;
                    if !input_text.ends_with('\n') {
                        stdin.write_all(b"\n")?;
                    }
                }
                stdin.flush()
            })?;
            if !input_open {
                drop(stdin);
                return finish_menu_child(child);
            }
            // An error here drops `child`, which kills fzf and releases its
            // registration.
            if let Some(on_ready) = on_ready.take() {
                on_ready()?;
            }

            // Late items are appended to fzf's stdin as they arrive; the shared
            // map lets the final selection be resolved back to an item.
            let pump_map = Arc::clone(&item_map);
            let late_items = late_items.clone();
            let (cancel_tx, cancel_rx) = bounded::<()>(1);
            let pump = thread::spawn(move || {
                let mut stdin = stdin;
                loop {
                    let first = select! {
                        recv(cancel_rx) -> _ => break,
                        recv(late_items) -> item => match item {
                            Ok(item) => item,
                            Err(_) => break,
                        },
                    };

                    let Ok(mut map) = pump_map.lock() else {
                        break;
                    };
                    let mut batch = Vec::with_capacity(64);
                    batch.push(first);
                    while batch.len() < 64 {
                        match late_items.try_recv() {
                            Ok(item) => batch.push(item),
                            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                        }
                    }

                    let mut encoded_batch = String::new();
                    for item in batch {
                        let key = item.fzf_key();
                        if map.contains_key(&key) {
                            continue;
                        }
                        encoded_batch.push_str(&format_stream_row(&item, &key, separator_mode));
                        encoded_batch.push('\n');
                        map.insert(key, item);
                    }

                    drop(map);
                    if (!encoded_batch.is_empty()
                        && stdin
                            .write_all(encoded_batch.as_bytes())
                            .and_then(|_| stdin.flush())
                            .is_err())
                        || cancel_rx.try_recv().is_ok()
                    {
                        break;
                    }
                }
            });

            let output = finish_menu_child(child);
            let _ = cancel_tx.try_send(());
            pump.join()
                .map_err(|_| anyhow!("fzf streaming input pump panicked"))?;
            output
        };
        let output = super::gamepad::run(
            cmd,
            shared.gamepad_navigation,
            keybinds,
            super::keybind::compact_action,
            run,
        )?;

        let item_map = item_map
            .lock()
            .map_err(|_| anyhow!("fzf streaming item map poisoned"))?;
        parse_fzf_output(output, &item_map, keybinds)
    }

    pub fn input(prompt: &str) -> Result<DialogOutcome<String>> {
        Self::input_with_options(&crate::menu::protocol::InputOptions::text(prompt))
    }

    /// Build the [`InputBuilder`](super::builder::InputBuilder) for visible
    /// text, forwarding prefill (`-q`) and ghost text verbatim. Empty values
    /// are skipped so `Some("")` never emits `-q ""` / `--ghost ""`.
    pub(crate) fn text_input_builder(
        options: &crate::menu::protocol::InputOptions,
    ) -> super::builder::InputBuilder {
        use crate::menu::protocol::InputKind;

        let builder = Self::builder().prompt(&options.prompt);
        let builder = match &options.kind {
            InputKind::Text {
                initial_text: Some(text),
            } if !text.is_empty() => builder.query(text),
            _ => builder,
        };
        let input = builder.input();
        match &options.placeholder {
            Some(placeholder) if !placeholder.is_empty() => input.ghost(placeholder),
            _ => input,
        }
    }

    /// Build the [`PasswordBuilder`](super::builder::PasswordBuilder) for
    /// hidden input, forwarding the placeholder verbatim via
    /// [`Header::Manual`].
    pub(crate) fn password_builder(
        options: &crate::menu::protocol::InputOptions,
    ) -> super::builder::PasswordBuilder {
        let builder = Self::builder().prompt(&options.prompt);
        // `Header::Manual` passes through verbatim: `Header::Default`
        // would add fzf padding (`"\n{text}\n "`) that must not leak into
        // `gum --placeholder`.
        let builder = match &options.placeholder {
            Some(placeholder) if !placeholder.is_empty() => {
                builder.header(Header::Manual(placeholder.clone()))
            }
            _ => builder,
        };
        builder.password()
    }

    /// Text or password input driven by shared [`InputOptions`](crate::menu::protocol::InputOptions),
    /// so all backends honor the same prompt shape (placeholder, pre-filled text).
    /// The placeholder renders as faded ghost text for plain input and as the
    /// placeholder line for password dialogs.
    pub fn input_with_options(
        options: &crate::menu::protocol::InputOptions,
    ) -> Result<DialogOutcome<String>> {
        if options.is_secret() {
            Self::password_builder(options).password_dialog()
        } else {
            Self::text_input_builder(options).input_dialog()
        }
    }

    pub fn message(message: &str) -> Result<()> {
        Self::builder().message(message).message_dialog()
    }

    /// Show a confirmation dialog with Yes focused by default.
    ///
    /// Use [`Self::builder`] with `confirm(..).default_no()` for destructive
    /// prompts so pressing Enter does not confirm them.
    pub fn confirm(message: &str) -> Result<ConfirmResult> {
        Self::builder().confirm(message).confirm_dialog()
    }

    pub fn password(prompt: &str) -> Result<DialogOutcome<String>> {
        Self::input_with_options(&crate::menu::protocol::InputOptions::password(prompt))
    }
}

#[cfg(test)]
mod mock_tests {
    use super::*;
    use crate::menu_utils::MockQueue;

    #[test]
    fn test_mock_select_returns_canned_item() {
        let _guard = MockQueue::new().select_index(1).guard();
        let items = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
        let result = FzfWrapper::builder().items(items).select().unwrap();
        match result {
            DialogOutcome::Submitted(sel) => assert_eq!(sel.items, vec!["beta".to_string()]),
            other => panic!("Expected Submitted, got {other:?}"),
        }
    }

    #[test]
    fn test_mock_select_cancel() {
        let _guard = MockQueue::new().cancel_selection().guard();
        let items = vec!["alpha".to_string()];
        let result = FzfWrapper::builder().items(items).select().unwrap();
        assert_eq!(result, DialogOutcome::Cancelled);
    }

    #[test]
    fn test_mock_multi_select_returns_all_canned_items() {
        let _guard = MockQueue::new().multi_select(vec![0, 2]).guard();
        let items = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
        let result = FzfWrapper::builder().items(items).select_many().unwrap();
        assert_eq!(
            result,
            DialogOutcome::Submitted(MenuSelection {
                items: vec!["alpha".to_string(), "gamma".to_string()],
                action: None,
            })
        );
    }

    #[test]
    fn select_one_preserves_submission_and_cancellation() {
        let _guard = MockQueue::new().select_index(0).cancel_selection().guard();
        let submitted = FzfWrapper::builder()
            .items(vec!["alpha".to_string()])
            .select_one()
            .unwrap();
        let cancelled = FzfWrapper::builder()
            .items(vec!["alpha".to_string()])
            .select_one()
            .unwrap();

        assert_eq!(submitted, DialogOutcome::Submitted("alpha".to_string()));
        assert_eq!(cancelled, DialogOutcome::Cancelled);
    }

    #[test]
    fn select_one_rejects_multiple_results() {
        let _guard = MockQueue::new().multi_select(vec![0, 1]).guard();
        let error = FzfWrapper::builder()
            .items(vec!["alpha".to_string(), "beta".to_string()])
            .select_one()
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "expected exactly one selected item, got 2"
        );
    }

    #[test]
    fn stream_source_supports_the_shared_single_item_terminal() {
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send("late".to_string()).unwrap();
        drop(tx);
        let _guard = MockQueue::new().select_index(0).guard();

        let outcome = FzfWrapper::builder().stream(rx).select_one().unwrap();

        assert_eq!(outcome, DialogOutcome::Submitted("late".to_string()));
    }

    #[test]
    fn padded_presentation_composes_multi_selection_and_keybinds() {
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            "edit-action",
        )];

        let _guard = MockQueue::new()
            .multi_select(vec![0, 2])
            .keybind_action("ctrl-e", vec![1])
            .guard();
        let multiple = FzfWrapper::builder()
            .items(vec![
                "alpha".to_string(),
                "beta".to_string(),
                "gamma".to_string(),
            ])
            .padded()
            .select_many()
            .unwrap();
        let keybind = FzfWrapper::builder()
            .items(vec!["alpha".to_string(), "beta".to_string()])
            .padded()
            .keybinds(&binds)
            .select()
            .unwrap();

        assert_eq!(
            multiple,
            DialogOutcome::Submitted(MenuSelection {
                items: vec!["alpha".to_string(), "gamma".to_string()],
                action: None,
            })
        );
        assert_eq!(
            keybind,
            DialogOutcome::Submitted(MenuSelection {
                items: vec!["beta".to_string()],
                action: Some("edit-action"),
            })
        );
    }

    #[test]
    fn select_menu_rejects_multi_selection_results() {
        use crate::menu_utils::MenuItem;

        let _guard = MockQueue::new().multi_select(vec![0, 1]).guard();
        let entries = vec![
            MenuItem::entry("alpha".to_string()),
            MenuItem::entry("beta".to_string()),
        ];
        let error = FzfWrapper::builder()
            .items(entries)
            .select_menu()
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "expected exactly one selected menu entry, got 2"
        );
    }

    #[test]
    fn fzf_status_distinguishes_cancellation_from_failure() {
        use std::os::unix::process::ExitStatusExt;

        let output = |code| std::process::Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: Vec::new(),
            stderr: b"renderer failed".to_vec(),
        };

        assert!(!fzf_was_cancelled(&output(0)).unwrap());
        assert!(!fzf_was_cancelled(&output(1)).unwrap());
        assert!(fzf_was_cancelled(&output(130)).unwrap());
        assert!(fzf_was_cancelled(&output(2)).is_err());
    }

    #[test]
    fn malformed_fzf_selection_is_an_error() {
        use std::os::unix::process::ExitStatusExt;

        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: b"label without fields\n".to_vec(),
            stderr: Vec::new(),
        };
        let items = HashMap::from([("known".to_string(), "value".to_string())]);

        let error = parse_fzf_output::<_, ()>(output, &items, &[]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "fzf returned a selection without an item key"
        );
    }

    #[test]
    fn keybind_token_is_peeled_and_mapped_to_action() {
        use std::os::unix::process::ExitStatusExt;

        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: b"action-0\nlabel\x1f\x1fknown\n".to_vec(),
            stderr: Vec::new(),
        };
        let items = HashMap::from([("known".to_string(), "value".to_string())]);
        let keybinds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            7u8,
        )];

        let outcome = parse_fzf_output(output, &items, &keybinds).unwrap();
        let selection = match outcome {
            DialogOutcome::Submitted(sel) => sel,
            other => panic!("Expected Submitted, got {other:?}"),
        };
        assert_eq!(selection.items, vec!["value"]);
        assert_eq!(selection.action, Some(7u8));
    }

    #[test]
    fn keybind_press_on_empty_list_yields_action_without_items() {
        use std::os::unix::process::ExitStatusExt;

        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: b"action-0\n".to_vec(),
            stderr: Vec::new(),
        };
        let items = HashMap::from([("known".to_string(), "value".to_string())]);
        let keybinds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            1u8,
        )];

        let outcome = parse_fzf_output(output, &items, &keybinds).unwrap();
        let selection = match outcome {
            DialogOutcome::Submitted(sel) => sel,
            other => panic!("Expected Submitted, got {other:?}"),
        };
        assert!(selection.items.is_empty());
        assert_eq!(selection.action, Some(1u8));
    }

    #[test]
    fn enter_submission_has_no_action() {
        use std::os::unix::process::ExitStatusExt;

        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: b"label\x1f\x1fknown\n".to_vec(),
            stderr: Vec::new(),
        };
        let items = HashMap::from([("known".to_string(), "value".to_string())]);
        let keybinds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            1u8,
        )];

        let outcome = parse_fzf_output(output, &items, &keybinds).unwrap();
        let selection = match outcome {
            DialogOutcome::Submitted(sel) => sel,
            other => panic!("Expected Submitted, got {other:?}"),
        };
        assert_eq!(selection.items, vec!["value"]);
        assert_eq!(selection.action, None);
    }

    #[test]
    fn unknown_keybind_token_is_an_error() {
        use std::os::unix::process::ExitStatusExt;

        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: b"ctrl-z\nlabel\x1f\x1fknown\n".to_vec(),
            stderr: Vec::new(),
        };
        let items = HashMap::from([("known".to_string(), "value".to_string())]);
        let keybinds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            1u8,
        )];

        let error = parse_fzf_output(output, &items, &keybinds).unwrap_err();
        assert_eq!(
            error.to_string(),
            "fzf returned unknown keybind token \"ctrl-z\""
        );
    }

    fn successful_output(stdout: impl Into<Vec<u8>>) -> std::process::Output {
        use std::os::unix::process::ExitStatusExt;

        std::process::Output {
            status: std::process::ExitStatus::from_raw(0),
            stdout: stdout.into(),
            stderr: Vec::new(),
        }
    }

    #[test]
    fn encoded_streaming_keybind_preserves_selection_and_typed_action() {
        let row = StreamingMenuItem::new("app", "one", "One", 42u8)
            .encode()
            .unwrap();
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-r").unwrap(),
            "run",
            "run",
        )];
        let output = successful_output(format!("action-0\n{row}\n"));

        let DialogOutcome::Submitted(selection) =
            parse_encoded_streaming_output::<u8, _>(output, &binds).unwrap()
        else {
            panic!("expected submission");
        };
        assert_eq!(selection.items[0].payload, 42);
        assert_eq!(selection.action, Some("run"));
    }

    #[test]
    fn encoded_streaming_keybind_can_submit_without_a_selection() {
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-r").unwrap(),
            "refresh",
            9u8,
        )];
        let DialogOutcome::Submitted(selection) =
            parse_encoded_streaming_output::<String, _>(successful_output("action-0\n"), &binds)
                .unwrap()
        else {
            panic!("expected submission");
        };
        assert!(selection.items.is_empty());
        assert_eq!(selection.action, Some(9));
    }

    #[test]
    fn encoded_streaming_enter_and_unknown_tokens_are_distinguished() {
        let row = StreamingMenuItem::new("app", "one", "One", 42u8)
            .encode()
            .unwrap();
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-r").unwrap(),
            "run",
            9u8,
        )];

        let DialogOutcome::Submitted(selection) =
            parse_encoded_streaming_output::<u8, _>(successful_output(format!("{row}\n")), &binds)
                .unwrap()
        else {
            panic!("expected submission");
        };
        assert_eq!(selection.action, None);

        let error =
            parse_encoded_streaming_output::<String, _>(successful_output("ctrl-z\n"), &binds)
                .unwrap_err();
        assert_eq!(
            error.to_string(),
            "fzf returned unknown keybind token \"ctrl-z\""
        );
    }

    #[test]
    fn mocked_live_streaming_returns_typed_keybind_action() {
        let (tx, rx) = crossbeam_channel::unbounded::<String>();
        tx.send("late".to_string()).unwrap();
        let _tx = tx;
        let _guard = MockQueue::new().keybind_action("ctrl-e", vec![1]).guard();
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            7u8,
        )];

        let result = FzfWrapper::builder()
            .stream(rx)
            .initial_items(vec!["static".to_string()])
            .keybinds(&binds)
            .select()
            .unwrap();
        assert_eq!(
            result,
            DialogOutcome::Submitted(MenuSelection {
                items: vec!["late".to_string()],
                action: Some(7),
            })
        );
    }

    #[test]
    fn menu_key_rejects_malformed_and_reserved_names() {
        assert!(MenuKey::new("").is_err());
        assert!(MenuKey::new("Ctrl-E").is_err());
        assert!(MenuKey::new("ctrl_e").is_err());
        assert!(MenuKey::new("ctrl e").is_err());
        assert!(MenuKey::new("not-a-real-key").is_err());
        assert!(MenuKey::new("ctrl-1").is_err());
        assert!(MenuKey::new("shift-a").is_err());
        assert!(MenuKey::new("f0").is_err());
        assert!(MenuKey::new("f13").is_err());
        assert!(MenuKey::new("ctrl-e").is_ok());
        assert!(MenuKey::new("f3").is_ok());
        assert!(MenuKey::new("alt-s").is_ok());
        assert!(MenuKey::new("alt-1").is_ok());
        assert!(MenuKey::new("ctrl-alt-r").is_ok());
        assert!(MenuKey::new("ctrl-shift-left").is_ok());
        assert!(MenuKey::new("ctrl-alt-shift-page-down").is_ok());
        assert!(MenuKey::new(String::from("ctrl-r")).is_ok());
        assert_eq!(MenuKey::new("ctrl-e").unwrap().display_name(), "Ctrl E");
        assert_eq!(
            MenuKey::new("ctrl-alt-shift-page-down")
                .unwrap()
                .display_name(),
            "Ctrl Alt Shift Page Down"
        );
        assert_eq!(MenuKey::new("f12").unwrap().display_name(), "F12");
        for reserved in [
            "esc", "ctrl-c", "enter", "tab", "ctrl-p", "ctrl-j", "up", "down",
        ] {
            assert!(
                MenuKey::new(reserved).is_err(),
                "{reserved} should be reserved"
            );
        }
        assert!(MenuKey::overriding("ctrl-g").is_ok());
        assert!(MenuKey::overriding("not-a-real-key").is_err());
    }

    #[test]
    fn mocked_keybind_returns_only_the_scripted_selection() {
        let _guard = MockQueue::new().keybind_action("ctrl-e", vec![1]).guard();
        let binds = [MenuKeybind::new(
            MenuKey::new("ctrl-e").unwrap(),
            "edit",
            7u8,
        )];

        let outcome = FzfWrapper::builder()
            .items(vec!["alpha".to_string(), "beta".to_string()])
            .keybinds(&binds)
            .select()
            .unwrap();

        assert_eq!(
            outcome,
            DialogOutcome::Submitted(MenuSelection {
                items: vec!["beta".to_string()],
                action: Some(7),
            })
        );
    }

    #[test]
    fn test_mock_stream_selection_merges_streamed_items() {
        let (tx, rx) = crossbeam_channel::unbounded::<String>();
        tx.send("late".to_string()).unwrap();
        let _tx = tx; // keep the channel open, mirroring a live producer

        let _guard = MockQueue::new().select_index(1).guard();
        let result = FzfWrapper::builder()
            .stream(rx)
            .initial_items(vec!["static".to_string()])
            .select()
            .unwrap();
        match result {
            DialogOutcome::Submitted(sel) => assert_eq!(sel.items, vec!["late".to_string()]),
            other => panic!("Expected Submitted, got {other:?}"),
        }
    }

    #[test]
    fn standard_menu_keeps_spacing_header() {
        let builder = FzfWrapper::menu();
        assert!(matches!(builder.shared.header, Some(Header::Default(text)) if text.is_empty()));
    }

    #[test]
    fn input_with_options_routes_text_to_input_mock() {
        use crate::menu::protocol::InputOptions;

        let _guard = MockQueue::new().input_string("typed").guard();
        let options = InputOptions::text_with_initial("Edit:", "prefill").with_placeholder("hint");
        let result = FzfWrapper::input_with_options(&options).unwrap();
        assert_eq!(result, DialogOutcome::Submitted("typed".to_string()));
    }

    #[test]
    fn input_with_options_routes_password_to_password_mock() {
        use crate::menu::protocol::InputOptions;

        let _guard = MockQueue::new().password("s3cr3t").guard();
        let options = InputOptions::password("Enter password:").with_placeholder("hint");
        let result = FzfWrapper::input_with_options(&options).unwrap();
        assert_eq!(result, DialogOutcome::Submitted("s3cr3t".to_string()));
    }

    #[test]
    fn text_builder_forwards_query_ghost_and_prompt() {
        use crate::menu::protocol::InputOptions;

        let options = InputOptions::text_with_initial("Edit:", "prefill").with_placeholder("hint");
        let builder = FzfWrapper::text_input_builder(&options);
        assert_eq!(builder.shared.prompt.as_deref(), Some("Edit:"));
        assert_eq!(builder.shared.initial_query.as_deref(), Some("prefill"));
        assert_eq!(builder.ghost_text.as_deref(), Some("hint"));
    }

    #[test]
    fn password_builder_uses_manual_header_verbatim() {
        use crate::menu::protocol::InputOptions;

        let options = InputOptions::password("P:").with_placeholder("hint");
        let builder = FzfWrapper::password_builder(&options);
        assert_eq!(builder.shared.prompt.as_deref(), Some("P:"));
        assert!(matches!(
            builder.shared.header,
            Some(Header::Manual(ref text)) if text == "hint"
        ));
        assert_eq!(
            builder.shared.header.as_ref().unwrap().to_fzf_string(),
            "hint"
        );
    }

    #[test]
    fn separator_mode_restores_raw_mode_when_the_search_clears() {
        let mut cmd = Command::new("fzf");
        configure_separator_mode(&mut cmd, true);
        let args = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(args.iter().any(|arg| arg == "--raw"));
        assert!(args.iter().any(|arg| arg.starts_with("--query=")));
        assert!(
            args.iter()
                .any(|arg| { arg.contains("change:transform") && arg.contains("disable-raw") })
        );
        assert!(
            args.iter()
                .any(|arg| arg.contains("change-query") && arg.contains("enable-raw"))
        );
    }

    #[test]
    fn live_separator_mode_keeps_the_cursor_across_reloads() {
        let mut live = Command::new("fzf");
        configure_separator_mode(&mut live, false);
        let live_args = live
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(
            !live_args.iter().any(|arg| arg.contains("result:best")),
            "{live_args:?}"
        );

        let mut fixed = Command::new("fzf");
        configure_separator_mode(&mut fixed, true);
        assert!(
            fixed
                .get_args()
                .any(|arg| arg.to_string_lossy().contains("result:best"))
        );
    }

    #[test]
    fn builders_skip_empty_prefill_and_placeholder() {
        use crate::menu::protocol::InputOptions;

        let options = InputOptions::text("E:");
        let builder = FzfWrapper::text_input_builder(&options);
        assert!(builder.shared.initial_query.is_none());
        assert!(builder.ghost_text.is_none());

        let password = InputOptions::password("P:");
        let builder = FzfWrapper::password_builder(&password);
        assert!(builder.shared.header.is_none());
    }
}
