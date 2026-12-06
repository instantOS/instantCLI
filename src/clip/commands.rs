use anyhow::Result;
use clap::Subcommand;

use crate::menu_utils::{ConfirmResult, FzfWrapper};
use crate::ui::prelude::*;

use super::{history, menu, service};

#[derive(Subcommand, Debug, Clone)]
pub enum ClipCommands {
    /// List clipboard history without opening a menu
    List,
    /// Restore an entry by ID (unambiguous prefixes are accepted)
    Copy { id: String },
    /// Edit a text entry in Neovim, then copy and save it as a new history entry
    Edit { id: String },
    /// Delete an entry by ID (unambiguous prefixes are accepted)
    Delete { id: String },
    /// Clear all clipboard history
    Clear {
        /// Skip the confirmation prompt
        #[arg(long)]
        yes: bool,
    },
    /// Install, enable, and start clipboard history capture
    Enable,
    /// Stop and disable clipboard history capture
    Disable,
    /// Show clipboard history capture status
    Status,
    /// Open clipboard history settings
    Settings,
    /// Render an entry for the interactive preview pane
    #[command(hide = true)]
    Preview { id: String },
    /// Capture clipboard changes (run by ins-clip.service)
    #[command(hide = true)]
    Watch,
    /// Store one clipboard change (run by wl-paste --watch)
    #[command(hide = true)]
    Store,
    /// Capture X11 clipboard changes (run by units from older versions)
    #[command(hide = true)]
    WatchX11,
}

pub fn handle_clip_command(command: &Option<ClipCommands>, gui: bool, debug: bool) -> Result<()> {
    if gui {
        anyhow::ensure!(
            command.is_none(),
            "--gui cannot be combined with a clip subcommand"
        );
        return launch_in_terminal(debug);
    }

    match command {
        None => interactive(),
        Some(ClipCommands::List) => list(),
        Some(ClipCommands::Copy { id }) => copy(id),
        Some(ClipCommands::Edit { id }) => super::edit::run(&history::find(id)?),
        Some(ClipCommands::Delete { id }) => delete(id),
        Some(ClipCommands::Clear { yes }) => clear(*yes),
        Some(ClipCommands::Enable) => enable(),
        Some(ClipCommands::Disable) => disable(),
        Some(ClipCommands::Status) => show_status(),
        Some(ClipCommands::Settings) => settings(),
        Some(ClipCommands::Preview { id }) => preview(id),
        Some(ClipCommands::Watch) => super::watch::run(),
        Some(ClipCommands::Store) => super::watch::store(),
        Some(ClipCommands::WatchX11) => super::x11_watch::run(),
    }
}

fn preview(id: &str) -> Result<()> {
    if let Some(entry) = history::load()?.into_iter().find(|entry| entry.id == id) {
        super::preview::render(&entry)?;
    }
    Ok(())
}

fn interactive() -> Result<()> {
    let backend = history::ClipBackend::detect()?;
    menu::run(backend)
}

fn settings() -> Result<()> {
    super::settings::run(history::ClipBackend::detect()?)
}

fn list() -> Result<()> {
    let entries = history::load()?;
    if get_output_format() == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&history::output_entries(&entries)?)?
        );
    } else if entries.is_empty() {
        emit(
            Level::Info,
            "clip.list.empty",
            "Clipboard history is empty.",
            None,
        );
    } else {
        for entry in entries {
            println!("{}  {}", entry.id, entry.summary);
        }
    }
    Ok(())
}

fn copy(id: &str) -> Result<()> {
    let entry = history::find(id)?;
    history::restore(&entry)?;
    emit(
        Level::Success,
        "clip.copied",
        &format!("Restored clipboard entry {}.", entry.id),
        Some(serde_json::json!({ "id": entry.id })),
    );
    Ok(())
}

fn delete(id: &str) -> Result<()> {
    let entry = history::find(id)?;
    history::delete(&entry)?;
    emit(
        Level::Success,
        "clip.deleted",
        &format!("Deleted clipboard entry {}.", entry.id),
        Some(serde_json::json!({ "id": entry.id })),
    );
    Ok(())
}

fn clear(skip_confirmation: bool) -> Result<()> {
    if !skip_confirmation
        && FzfWrapper::builder()
            .confirm("Permanently clear all clipboard history?")
            .default_no()
            .confirm_dialog()?
            != ConfirmResult::Yes
    {
        return Ok(());
    }
    let count = history::clear()?;
    emit(
        Level::Success,
        "clip.cleared",
        &format!("Cleared {count} clipboard entries."),
        Some(serde_json::json!({ "deleted": count })),
    );
    Ok(())
}

fn enable() -> Result<()> {
    let backend = history::ClipBackend::detect()?;
    if service::enable(backend)? {
        emit(
            Level::Success,
            "clip.service.enabled",
            &format!(
                "Clipboard history capture is enabled and running with {}.",
                backend.name()
            ),
            None,
        );
        warn_about_conflicts(&service::status(backend).conflicts);
    }
    Ok(())
}

fn warn_about_conflicts(conflicts: &[String]) {
    if conflicts.is_empty() {
        return;
    }
    emit(
        Level::Warn,
        "clip.service.conflicts",
        &format!(
            "Other clipboard managers are running ({}). They may take over the clipboard or record duplicate history; consider disabling them.",
            conflicts.join(", ")
        ),
        Some(serde_json::json!({ "conflicts": conflicts })),
    );
}

fn disable() -> Result<()> {
    service::disable()?;
    emit(
        Level::Success,
        "clip.service.disabled",
        "Clipboard history capture is disabled.",
        None,
    );
    Ok(())
}

fn show_status() -> Result<()> {
    let backend = history::ClipBackend::detect()?;
    let status = service::status(backend);
    let entries = if status.installed {
        history::load()?.len()
    } else {
        0
    };
    let data = serde_json::json!({
        "backend": status.backend,
        "installed": status.installed,
        "enabled": status.enabled,
        "active": status.active,
        "legacy_active": status.legacy_active,
        "entries": entries,
        "conflicts": status.conflicts,
    });
    if get_output_format() == OutputFormat::Json {
        println!("{}", serde_json::to_string_pretty(&data)?);
    } else {
        println!("Backend: {}", status.backend.name());
        println!(
            "Clipboard capture: {}",
            if status.active { "running" } else { "stopped" }
        );
        println!(
            "Starts on login: {}",
            if status.enabled { "yes" } else { "no" }
        );
        println!(
            "Backend installed: {}",
            if status.installed { "yes" } else { "no" }
        );
        println!("History entries: {entries}");
        if status.legacy_active && !status.active {
            println!(
                "An older capture service is still running; run `ins clip enable` to migrate it."
            );
        } else if status.enabled && !status.active {
            println!("Capture is enabled but not running in this session.");
            println!("Run `ins clip enable` to start it; if it keeps failing, run");
            println!("`ins doctor run session-environment`.");
        }
        warn_about_conflicts(&status.conflicts);
    }
    Ok(())
}

fn launch_in_terminal(debug: bool) -> Result<()> {
    let mut args = Vec::new();
    if debug {
        args.push("--debug".to_string());
    }
    args.push("clip".to_string());
    let executable = std::env::current_exe()?;
    instantos_terminal::Launcher::new(executable.as_os_str())
        .app_id("ins-clip")
        .title("Clipboard History")
        .args(args)
        .spawn_detached()
        .map(|_| ())
        .map_err(Into::into)
}
