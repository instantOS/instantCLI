use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};

use crate::menu_utils::{
    ConfirmResult, DialogOutcome, FilePickerBuilder, FilePickerScope, FzfWrapper,
};

use super::clipboard::{copy_secret_to_clipboard, ensure_clipboard_target};
use super::content::{
    find_otp_uri_line, first_secret_line, replace_otp_uri_line, should_export_output,
    write_export_file,
};
use super::dependencies::{ensure_clipboard_dependencies, maybe_notify};
use super::names::{
    normalize_file_entry_name, normalize_otp_name, sanitize_entry_name, suggested_file_entry_name,
    suggested_otp_entry_name,
};
use super::otp::{OtpAuth, OtpKind, replace_hotp_counter};
use super::pass_cli::{run_status, run_status_with_input, run_stdout};
use super::paths::entry_destination;
use super::prompts::{
    GenerateTarget, confirm_export_instead, confirm_generate_target, maybe_confirm_overwrite,
    prompt_export_destination, prompt_otp_uri, prompt_password_with_confirmation,
    prompt_text_value, resolve_entry_name, resolve_entry_name_with_suggestion,
};
use super::store::{ensure_password_store_dir, load_entries, record_frecency};
use super::types::{EntryKind, PassEntry};

pub(super) fn insert_password_entry(name: Option<String>) -> Result<()> {
    insert_password_entry_with_prefix(name, None)
}

/// Reject names whose suffix makes them OTP or file entries.
pub(super) fn ensure_password_name(name: &str) -> Result<()> {
    match EntryKind::from_key(name) {
        EntryKind::Password => Ok(()),
        EntryKind::Otp => bail!("'{name}' is reserved for OTP entries"),
        EntryKind::File => bail!("'{name}' is reserved for file entries"),
    }
}

pub(super) fn insert_password_entry_with_prefix(
    name: Option<String>,
    prefix: Option<&str>,
) -> Result<()> {
    let entry_name = resolve_entry_name(name, prefix, "New pass entry")?;
    ensure_password_name(&entry_name)?;
    let password = prompt_password_with_confirmation("New password")?;
    insert_password(&entry_name, &password)?;
    maybe_notify("Pass", &format!("Stored password for {entry_name}"));
    Ok(())
}

pub(super) fn generate_password_entry(name: Option<String>, length: usize) -> Result<()> {
    generate_password_entry_with_prefix(name, None, length)
}

pub(super) fn generate_password_entry_with_prefix(
    name: Option<String>,
    prefix: Option<&str>,
    length: usize,
) -> Result<()> {
    if length == 0 {
        bail!("Password length must be greater than zero");
    }

    let entry_name = resolve_entry_name(name, prefix, "Generated pass entry")?;
    ensure_password_name(&entry_name)?;
    let target = confirm_generate_target(&entry_name)?;

    let len = length.to_string();
    run_status(generate_password_args(target, &entry_name, &len))?;

    match target {
        GenerateTarget::NewEntry => maybe_notify(
            "Pass",
            &format!("Generated {length}-character password for {entry_name}"),
        ),
        GenerateTarget::ExistingEntry => {
            maybe_notify("Pass", &format!("Replaced password for {entry_name}"));
        }
    }
    Ok(())
}

/// Arguments for `pass generate`.
///
/// Existing entries use `--in-place` so their login, URL, notes and OTP lines
/// survive; new entries use `-f` because overwrite confirmation is handled
/// before this point.
pub(super) fn generate_password_args<'a>(
    target: GenerateTarget,
    entry_name: &'a str,
    length: &'a str,
) -> [&'a str; 4] {
    let mode = match target {
        GenerateTarget::NewEntry => "-f",
        GenerateTarget::ExistingEntry => "--in-place",
    };
    ["generate", mode, entry_name, length]
}

pub(super) fn insert_otp_entry(name: Option<String>) -> Result<()> {
    insert_otp_entry_with_prefix(name, None)
}

pub(super) fn insert_otp_entry_with_prefix(
    name: Option<String>,
    prefix: Option<&str>,
) -> Result<()> {
    let raw_name = resolve_entry_name(name, prefix, "New OTP entry")?;
    let entry_name = normalize_otp_name(&raw_name);
    maybe_confirm_overwrite(&entry_name)?;

    let otp_uri =
        prompt_otp_uri("New OTP URI")?.ok_or_else(|| anyhow!("OTP creation cancelled"))?;

    store_otp_entry(&raw_name, &entry_name, &otp_uri)
}

pub(super) fn insert_otp_entry_from_clipboard_with_prefix(
    prefix: Option<&str>,
    otp_uri: &str,
) -> Result<()> {
    let suggestion = suggested_otp_entry_name(otp_uri);
    let raw_name = resolve_entry_name_with_suggestion(
        None,
        prefix,
        "New OTP entry from clipboard",
        suggestion.as_deref(),
    )?;
    let entry_name = normalize_otp_name(&raw_name);
    maybe_confirm_overwrite(&entry_name)?;

    store_otp_entry(&raw_name, &entry_name, otp_uri)
}

fn store_otp_entry(raw_name: &str, entry_name: &str, otp_uri: &str) -> Result<()> {
    super::otp::validate_otp_uri(otp_uri)?;
    // `pass otp insert` reads the URI from stdin; it does not accept it as an
    // argument (extra positional arguments are ignored, leaving the URI empty).
    run_status_with_input(["otp", "insert", "-f", entry_name], otp_uri)?;

    maybe_notify("Pass", &format!("Stored OTP entry for {raw_name}"));
    Ok(())
}

pub(super) fn insert_file_entry_with_prefix(prefix: Option<&str>) -> Result<()> {
    let path = match FilePickerBuilder::new()
        .scope(FilePickerScope::Files)
        .hint("Select a file to store in the password store")
        .pick_one()?
    {
        DialogOutcome::Submitted(path) => path,
        DialogOutcome::Cancelled => return Ok(()),
    };

    let suggestion = suggested_file_entry_name(&path);
    let entry_name =
        resolve_entry_name_with_suggestion(None, prefix, "New file entry", Some(&suggestion))?;
    let entry_name = normalize_file_entry_name(&entry_name);

    let data = fs::read(&path).with_context(|| format!("Failed to read {}", path.display()))?;
    insert_file(&entry_name, &data)?;
    maybe_notify(
        "Pass",
        &format!("Stored file {} as {}", path.display(), entry_name),
    );
    Ok(())
}

pub(super) fn run_primary_action(entry: &PassEntry) -> Result<()> {
    match entry.kind {
        EntryKind::File => export_entry(entry, None),
        EntryKind::Password => copy_password_entry(entry),
        EntryKind::Otp => copy_otp_entry(entry),
    }
}

pub(super) fn copy_password_entry(entry: &PassEntry) -> Result<()> {
    if !entry.is_password_entry() {
        bail!("Entry '{}' is not a password entry", entry.display_name);
    }
    let key = entry.primary_key();
    let output = run_stdout(["show", key])?;

    if should_export_output(entry, &output) && confirm_export_instead(&entry.display_name)? {
        let destination = prompt_export_destination(&entry.display_name, None)?;
        write_export_file(&destination, &output)?;
        maybe_notify(
            "Pass",
            &format!(
                "Exported '{}' to {}",
                entry.display_name,
                destination.display()
            ),
        );
        return Ok(());
    }

    ensure_clipboard_dependencies()?;
    let secret = first_secret_line(&output).ok_or_else(|| {
        anyhow!(
            "Entry '{}' does not contain a password line",
            entry.display_name
        )
    })?;

    let cleared_after = copy_secret_to_clipboard(secret.as_bytes())?;
    maybe_notify(
        "Pass",
        &copied_notification("password", &entry.display_name, cleared_after),
    );
    Ok(())
}

pub(super) fn copy_otp_entry(entry: &PassEntry) -> Result<()> {
    let otp_key = entry.otp_key()?;

    // Generating an HOTP code advances the stored counter. Verify that the
    // code can be delivered before consuming one, then store the counter
    // before copying so the same code is never handed out twice.
    ensure_clipboard_target()?;
    ensure_clipboard_dependencies()?;
    let code = generate_otp_code(entry, otp_key)?;

    if code.is_empty() {
        bail!("OTP output for '{}' was empty", entry.display_name);
    }

    let cleared_after = copy_secret_to_clipboard(code.as_bytes())?;
    maybe_notify(
        "Pass",
        &copied_notification("OTP code", &entry.display_name, cleared_after),
    );
    Ok(())
}

/// Notification text for a copied secret, mentioning when it is cleared.
pub(super) fn copied_notification(
    kind: &str,
    entry_name: &str,
    cleared_after: Option<u64>,
) -> String {
    match cleared_after {
        Some(seconds) => format!("Copied {kind} for {entry_name} (clears in {seconds}s)"),
        None => format!("Copied {kind} for {entry_name}"),
    }
}

/// Generate an OTP code for the entry.
///
/// Both TOTP and HOTP URIs are parsed and generated locally. HOTP entries have
/// their advanced counter written back before the code is returned, using
/// pass-otp's convention that the stored counter is the last one that was
/// used.
pub(super) fn generate_otp_code(entry: &PassEntry, otp_key: &str) -> Result<String> {
    let raw = run_stdout(["show", otp_key])?;
    let content = std::str::from_utf8(&raw)
        .with_context(|| format!("OTP entry '{}' is not valid UTF-8", entry.display_name))?;
    let uri = find_otp_uri_line(content.as_bytes()).ok_or_else(|| {
        anyhow!(
            "OTP entry '{}' does not contain an otpauth URI",
            entry.display_name
        )
    })?;
    let auth = OtpAuth::parse(uri).with_context(|| {
        format!(
            "OTP entry '{}' contains an invalid OTP URI",
            entry.display_name
        )
    })?;

    match auth.kind() {
        OtpKind::Totp => auth
            .generate_totp()
            .with_context(|| format!("Failed to generate OTP code for '{}'", entry.display_name)),
        OtpKind::Hotp => {
            let counter = auth.next_hotp_counter().with_context(|| {
                format!(
                    "Failed to advance the HOTP counter for '{}'",
                    entry.display_name
                )
            })?;
            let code = auth.generate_hotp(counter).with_context(|| {
                format!("Failed to generate OTP code for '{}'", entry.display_name)
            })?;
            let updated_uri = replace_hotp_counter(uri, counter).with_context(|| {
                format!(
                    "Failed to update the HOTP counter for '{}'",
                    entry.display_name
                )
            })?;
            let updated_content =
                replace_otp_uri_line(content, uri, &updated_uri).ok_or_else(|| {
                    anyhow!(
                        "Failed to replace the HOTP counter in '{}'",
                        entry.display_name
                    )
                })?;
            replace_entry_content(otp_key, &updated_content).with_context(|| {
                format!(
                    "Failed to store the advanced HOTP counter for '{}'",
                    entry.display_name
                )
            })?;
            Ok(code)
        }
    }
}

/// Replace an entry's content without asking for confirmation.
///
/// Used for internal state updates such as advancing an HOTP counter after
/// the caller has already decided to modify the entry.
fn replace_entry_content(key: &str, content: &str) -> Result<()> {
    run_status_with_input(["insert", "-m", "-f", key], content)
}

pub(super) fn copy_otp_flow(name: Option<String>) -> Result<()> {
    let store_dir = ensure_password_store_dir()?;
    let entries = load_entries(&store_dir)?;
    let entry = select_entry(name, &entries, true)?.ok_or_else(|| anyhow!("OTP copy cancelled"))?;
    copy_otp_entry(&entry)?;
    record_frecency(&entry.display_name)?;
    Ok(())
}

pub(super) fn export_entry_flow(name: Option<String>, path: Option<String>) -> Result<()> {
    let store_dir = ensure_password_store_dir()?;
    let entries = load_entries(&store_dir)?;
    let entry = select_entry(name, &entries, false)?.ok_or_else(|| anyhow!("Export cancelled"))?;

    export_entry(&entry, path)?;
    record_frecency(&entry.display_name)?;
    Ok(())
}

pub(super) fn export_entry(entry: &PassEntry, path: Option<String>) -> Result<()> {
    let key = entry.primary_key();
    let output = run_stdout(["show", key])?;
    let destination = prompt_export_destination(&entry.display_name, path)?;
    write_export_file(&destination, &output)?;

    maybe_notify(
        "Pass",
        &format!(
            "Exported '{}' to {}",
            entry.display_name,
            destination.display()
        ),
    );
    Ok(())
}

pub(super) fn delete_entry_flow(name: Option<String>) -> Result<()> {
    let store_dir = ensure_password_store_dir()?;
    let entries = load_entries(&store_dir)?;
    let entry = select_entry(name, &entries, false)?.ok_or_else(|| anyhow!("Delete cancelled"))?;
    delete_entry(&entry)
}

pub(super) fn delete_entry(entry: &PassEntry) -> Result<()> {
    let confirm_message = match entry.kind {
        EntryKind::Password => format!("Delete password entry '{}'?", entry.display_name),
        EntryKind::Otp => format!("Delete OTP entry '{}'?", entry.display_name),
        EntryKind::File => format!("Delete file entry '{}'?", entry.display_name),
    };

    if !matches!(
        FzfWrapper::builder()
            .confirm(&confirm_message)
            .default_no()
            .confirm_dialog()?,
        ConfirmResult::Yes
    ) {
        return Ok(());
    }

    remove_pass_entry(entry.primary_key())?;

    maybe_notify("Pass", &format!("Deleted '{}'", entry.display_name));
    Ok(())
}

pub(super) fn remove_pass_entry(key: &str) -> Result<()> {
    run_status(["rm", "-f", key])
}

pub(super) fn select_entry(
    name: Option<String>,
    entries: &[PassEntry],
    otp_required: bool,
) -> Result<Option<PassEntry>> {
    if let Some(name) = name {
        return resolve_entry_by_name(entries, &name, otp_required).map(Some);
    }

    let candidates: Vec<PassEntry> = if otp_required {
        entries
            .iter()
            .filter(|entry| entry.has_otp())
            .cloned()
            .collect()
    } else {
        entries.to_vec()
    };

    if candidates.is_empty() {
        return Ok(None);
    }

    match FzfWrapper::builder()
        .prompt(if otp_required {
            "OTP entry"
        } else {
            "Pass entry"
        })
        .header(if otp_required {
            "Select an entry with OTP support"
        } else {
            "Select a pass entry"
        })
        .items(candidates)
        .select_one()?
    {
        crate::menu_utils::DialogOutcome::Submitted(entry) => Ok(Some(entry)),
        crate::menu_utils::DialogOutcome::Cancelled => Ok(None),
    }
}

pub(super) fn resolve_entry_by_name(
    entries: &[PassEntry],
    name: &str,
    otp_required: bool,
) -> Result<PassEntry> {
    let exact = name.trim();

    entries
        .iter()
        .find(|entry| entry.display_name == exact && (!otp_required || entry.has_otp()))
        .cloned()
        .ok_or_else(|| anyhow!("No pass entry matched '{}'", exact))
}

pub(super) fn rename_entry_interactive(entry: &PassEntry) -> Result<()> {
    let current_leaf = entry
        .display_name
        .rsplit('/')
        .next()
        .unwrap_or(&entry.display_name);
    let new_name = prompt_text_value(
        "New entry name",
        Some("Rename pass entry"),
        false,
        Some(current_leaf),
        Some(current_leaf),
    )?
    .ok_or_else(|| anyhow!("Rename cancelled"))?;

    if let Some(target) = rename_entry(entry, &new_name)? {
        maybe_notify(
            "Pass",
            &format!("Renamed '{}' to '{}'", entry.display_name, target),
        );
    }
    Ok(())
}

/// Normalize a new leaf name for the entry's kind.
pub(super) fn rename_leaf(entry: &PassEntry, new_name: &str) -> Result<String> {
    let new_name = sanitize_entry_name(new_name)?;
    if new_name.contains('/') {
        bail!("Enter a single entry name; use Move to change folders");
    }
    Ok(match entry.kind {
        EntryKind::Password => {
            ensure_password_name(&new_name)?;
            new_name
        }
        EntryKind::Otp => normalize_otp_name(&new_name),
        EntryKind::File => normalize_file_entry_name(&new_name),
    })
}

pub(super) fn rename_entry(entry: &PassEntry, new_name: &str) -> Result<Option<String>> {
    let leaf = rename_leaf(entry, new_name)?;
    let (folder, current_leaf) = match entry.display_name.rsplit_once('/') {
        Some((folder, leaf)) => (Path::new(folder), leaf),
        None => (Path::new(""), entry.display_name.as_str()),
    };
    if leaf == current_leaf {
        return Ok(None);
    }

    let store = ensure_password_store_dir()?;
    let target = entry_destination(&store, folder, &leaf)?;
    move_pass_entry(&entry.display_name, &target)?;
    Ok(Some(target))
}

pub(super) fn upsert_otp_entry_interactive(entry: &PassEntry) -> Result<()> {
    let otp_uri = prompt_otp_uri(if entry.has_otp() {
        "Edit OTP URI"
    } else {
        "Create OTP URI"
    })?
    .ok_or_else(|| anyhow!("OTP edit cancelled"))?;

    let key = if entry.has_otp() {
        entry.display_name.clone()
    } else {
        normalize_otp_name(&entry.display_name)
    };

    run_status_with_input(["otp", "insert", "-f", &key], &otp_uri)?;

    maybe_notify("Pass", &format!("Updated OTP for {}", entry.display_name));
    Ok(())
}

fn move_pass_entry(from: &str, to: &str) -> Result<()> {
    // pass force-moves when stdin is not a tty, so the destination must have
    // been validated by entry_destination before this point.
    run_status(["mv", "--", from, to])
}

pub(super) fn open_store_lazygit(store_dir: &Path) -> Result<()> {
    if !store_dir.join(".git").exists() {
        FzfWrapper::message(
            "Run `ins pass setup` to create a Git repository for your password store and use LazyGit.",
        )?;
        return Ok(());
    }

    Command::new("lazygit")
        .current_dir(store_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .with_context(|| {
            format!(
                "Failed to launch LazyGit in {} (is lazygit installed?)",
                store_dir.display()
            )
        })?;

    Ok(())
}

pub(super) fn pass_edit_editor() -> &'static str {
    "nvim --clean -n"
}

const PASS_EDIT_UNCHANGED: &str = "Password unchanged.\n";

pub(super) fn pass_edit_was_unchanged(status: std::process::ExitStatus, stderr: &str) -> bool {
    // pass also exits with 1 for decryption and other failures.
    status.code() == Some(1) && stderr.trim() == PASS_EDIT_UNCHANGED.trim_end()
}

pub(super) fn read_pass_edit_stderr(
    mut stderr: impl Read,
    mut terminal: impl Write,
) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut forwarded = 0;
    let mut buffer = [0; 4096];

    loop {
        let count = match stderr.read(&mut buffer) {
            Ok(0) => return Ok(output),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        output.extend_from_slice(&buffer[..count]);

        // Keep pass's interactive retry prompt visible even without a newline.
        if !PASS_EDIT_UNCHANGED.as_bytes().starts_with(&output) {
            let _ = terminal.write_all(&output[forwarded..]);
            forwarded = output.len();
        }
    }
}

pub(super) fn edit_password_entry(entry: &PassEntry) -> Result<()> {
    if !entry.is_password_entry() {
        bail!("Entry '{}' is not a password entry", entry.display_name);
    }
    let key = entry.primary_key();

    let mut child = Command::new("pass")
        .args(["edit", key])
        .env("EDITOR", pass_edit_editor())
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Failed to launch `pass edit` for '{key}'"))?;
    let stderr = child
        .stderr
        .take()
        .context("Failed to capture `pass edit` stderr")?;
    let output = read_pass_edit_stderr(stderr, io::stderr());
    let status = child.wait().context("Failed to wait for `pass edit`")?;
    let output = output.context("Failed to read `pass edit` diagnostics")?;
    let stderr = String::from_utf8_lossy(&output);
    let diagnostic = stderr.trim();

    if status.success() {
        maybe_notify(
            "Pass",
            &format!("Updated password for {}", entry.display_name),
        );
        return Ok(());
    }

    if pass_edit_was_unchanged(status, diagnostic) {
        return Ok(());
    }

    if diagnostic.is_empty() {
        bail!("`pass edit` failed for '{key}' with status {status}");
    }
    bail!("`pass edit` failed for '{key}': {diagnostic}");
}

pub(super) fn insert_password(key: &str, password: &str) -> Result<()> {
    insert_entry_bytes(key, password.as_bytes(), true)
}

pub(super) fn insert_file(key: &str, data: &[u8]) -> Result<()> {
    insert_entry_bytes(key, data, false)
}

fn insert_entry_bytes(key: &str, data: &[u8], append_newline: bool) -> Result<()> {
    maybe_confirm_overwrite(key)?;

    let mut child = Command::new("pass")
        .args(["insert", "-m", "-f", key])
        .stdin(Stdio::piped())
        .spawn()
        .with_context(|| format!("Failed to start `pass insert` for '{key}'"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(data)
            .context("Failed to write entry data to `pass insert`")?;
        if append_newline {
            stdin.write_all(b"\n").ok();
        }
    }

    let status = child
        .wait()
        .with_context(|| format!("Failed to wait for `pass insert` for '{key}'"))?;

    if !status.success() {
        bail!("`pass insert` failed for '{key}'");
    }

    Ok(())
}
