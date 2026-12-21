use super::{
    EmulatorLauncher, LaunchCommand, LaunchCommandKind, LaunchWrappers, ProtonSelection, WineRunner,
};
use crate::ui::catppuccin::colors;
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

/// A labelled detail derived from the best-effort parsed view of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaunchCommandDetail {
    pub label: &'static str,
    pub value: String,
}

impl LaunchCommandDetail {
    fn new(label: &'static str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
        }
    }
}

/// Human-readable details derived from the parsed view of a launch command.
///
/// This is advisory metadata only: the raw command remains authoritative and
/// must stay visible alongside these details. Unrecognized manual commands
/// produce no details beyond any recognized wrappers.
pub(crate) fn details(command: &LaunchCommand) -> Vec<LaunchCommandDetail> {
    let spec = command.parsed();
    let mut details = wrapper_details(&spec.wrappers);

    match &spec.kind {
        LaunchCommandKind::Manual { .. } => {}
        LaunchCommandKind::Steam(steam) => {
            details.push(LaunchCommandDetail::new(
                "Steam app ID",
                steam.app_id.to_string(),
            ));
        }
        LaunchCommandKind::Wine(wine) => {
            details.push(LaunchCommandDetail::new(
                "Runner",
                match wine.runner {
                    WineRunner::UmuRun => "umu-run",
                    WineRunner::Wine => "wine",
                },
            ));
            details.push(LaunchCommandDetail::new(
                "Executable",
                wine.executable.display().to_string(),
            ));
            if let Some(working_dir) = &wine.working_dir {
                details.push(LaunchCommandDetail::new(
                    "Working directory",
                    working_dir.display().to_string(),
                ));
            }
            if let Some(prefix) = &wine.prefix {
                details.push(LaunchCommandDetail::new(
                    "Prefix",
                    prefix.display().to_string(),
                ));
            }
            if matches!(wine.runner, WineRunner::UmuRun) {
                details.push(LaunchCommandDetail::new(
                    "Proton",
                    proton_label(&wine.proton),
                ));
            }
        }
        LaunchCommandKind::Emulator(emulator) => {
            details.push(LaunchCommandDetail::new(
                "Emulator",
                format!(
                    "{} ({})",
                    emulator.platform.name(),
                    emulator.platform.system_name()
                ),
            ));
            details.push(LaunchCommandDetail::new(
                "Launcher",
                emulator_launcher_label(&emulator.launcher),
            ));
            details.push(LaunchCommandDetail::new(
                "Game",
                emulator.game.display().to_string(),
            ));
            details.push(LaunchCommandDetail::new(
                "Fullscreen",
                if emulator.options.fullscreen {
                    "Yes"
                } else {
                    "No"
                },
            ));
            if emulator.options.batch_mode {
                details.push(LaunchCommandDetail::new("Batch mode", "Yes"));
            }
            if let Some(data_path) = &emulator.options.data_path {
                details.push(LaunchCommandDetail::new(
                    "Data path",
                    data_path.display().to_string(),
                ));
            }
            if let Some(game_config) = &emulator.options.game_config {
                details.push(LaunchCommandDetail::new(
                    "Game config",
                    game_config.display().to_string(),
                ));
            }
        }
    }

    details
}

/// Plain-text detail lines for previews that are not built with
/// [`PreviewBuilder`].
pub(crate) fn plain_details(command: &LaunchCommand) -> Vec<String> {
    details(command)
        .into_iter()
        .map(|detail| format!("{}: {}", detail.label, detail.value))
        .collect()
}

fn wrapper_details(wrappers: &LaunchWrappers) -> Vec<LaunchCommandDetail> {
    let mut details = Vec::new();
    if wrappers.gamemode {
        details.push(LaunchCommandDetail::new("Gamemode", "gamemoderun"));
    }
    if let Some(gamescope) = &wrappers.gamescope {
        let mut value = String::from("gamescope");
        for option in &gamescope.options {
            value.push(' ');
            value.push_str(&super::render::shell_escape(option));
        }
        details.push(LaunchCommandDetail::new("Gamescope", value));
    }
    details
}

fn proton_label(proton: &ProtonSelection) -> String {
    match proton {
        ProtonSelection::UmuProtonLatest => "Default (latest umu-Proton)".to_string(),
        ProtonSelection::GeProtonLatest => "GE-Proton".to_string(),
        ProtonSelection::Custom(path) => path.display().to_string(),
    }
}

fn emulator_launcher_label(launcher: &EmulatorLauncher) -> String {
    match launcher {
        EmulatorLauncher::Flatpak { app_id } => format!("Flatpak ({app_id})"),
        EmulatorLauncher::Native { command } => format!("Native ({command})"),
        EmulatorLauncher::AppImage { path } => format!("AppImage ({})", path.display()),
    }
}

/// Append a structured launch command preview to a builder.
///
/// The raw command is always shown verbatim. Manual commands without
/// recognized wrappers keep the compact single-field preview.
pub(crate) fn append_preview(
    mut builder: PreviewBuilder,
    command: &LaunchCommand,
) -> PreviewBuilder {
    let details = details(command);
    if details.is_empty() {
        return builder.field("Launch", command.as_str());
    }

    builder = builder.line(colors::MAUVE, Some(NerdFont::Rocket), "Launch Command");
    for detail in details {
        builder = builder.field_indented(detail.label, &detail.value);
    }
    builder.field_indented("Command", command.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview_text(command: &str, width: usize) -> String {
        let builder = PreviewBuilder::new().width(Some(width));
        let preview = append_preview(builder, &LaunchCommand::from_shell(command));
        crate::ui::text::strip_ansi(&preview.build_string())
    }

    #[test]
    fn summarizes_umu_run_commands_including_working_directory() {
        let command = "cd -- '/games/My Game' && WINEPREFIX='/prefix dir' umu-run '/games/My Game/Game64.exe'";
        let preview = preview_text(command, 120);

        for expected in [
            "Launch Command",
            "Runner: umu-run",
            "Executable: /games/My Game/Game64.exe",
            "Working directory: /games/My Game",
            "Prefix: /prefix dir",
            "Proton: Default (latest umu-Proton)",
            "Command: cd -- '/games/My Game' && WINEPREFIX='/prefix dir' umu-run '/games/My Game/Game64.exe'",
        ] {
            assert!(
                preview.contains(expected),
                "missing {expected:?} in:\n{preview}"
            );
        }
    }

    #[test]
    fn summarizes_wrappers_steam_and_emulators() {
        let emulator = preview_text(
            "gamemoderun gamescope -f -W 1280 -- flatpak run net.pcsx2.PCSX2 -batch -fullscreen -- '/games/Game.iso'",
            160,
        );
        for expected in [
            "Gamemode: gamemoderun",
            "Gamescope: gamescope -f -W 1280",
            "Emulator: PCSX2 (PlayStation 2)",
            "Launcher: Flatpak (net.pcsx2.PCSX2)",
            "Game: /games/Game.iso",
            "Fullscreen: Yes",
            "Batch mode: Yes",
            "Command:",
        ] {
            assert!(
                emulator.contains(expected),
                "missing {expected:?} in:\n{emulator}"
            );
        }

        let steam = preview_text("steam steam://rungameid/12345", 120);
        assert!(steam.contains("Steam app ID: 12345"));
        assert!(steam.contains("Command: steam steam://rungameid/12345"));
    }

    #[test]
    fn manual_commands_without_wrappers_stay_compact() {
        let preview = preview_text("echo hello", 120);
        assert!(preview.contains("Launch: echo hello"));
        assert!(!preview.contains("Launch Command"));
        assert!(!preview.contains("Runner:"));
    }

    #[test]
    fn manual_commands_keep_recognized_wrappers_visible() {
        let preview = preview_text("gamemoderun echo hello", 120);
        assert!(preview.contains("Gamemode: gamemoderun"));
        assert!(preview.contains("Command: gamemoderun echo hello"));
    }
}
