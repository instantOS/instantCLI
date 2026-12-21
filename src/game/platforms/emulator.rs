use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::game::launch_command::{
    EmulatorLaunchCommand, EmulatorLauncher, EmulatorOptions, EmulatorPlatform, LaunchCommand,
    LaunchCommandKind, LaunchCommandSpec,
};
use crate::menu_utils::{ConfirmResult, DialogOutcome, FzfPreview, FzfSelectable, FzfWrapper};
use crate::ui::catppuccin::{colors, format_icon_colored};
use crate::ui::nerd_font::NerdFont;

use super::LaunchCommandBuilderContext;
use super::appimage_finder::find_appimages;
use super::discovery::{DiscoveryLaunchHint, EmulatorSaveSource, switch};
use super::flatpak::is_flatpak_app_installed;
use super::prompts::{
    FileSelectionPrompt, ask_fullscreen, confirm_value, select_file_with_validation,
};
use super::validation::{
    format_valid_extensions, has_valid_extension, validate_chd, validate_game_file,
};

/// Deterministic preference: known AppImages, native command, then Flatpak.
/// Callers doing discovery can provide an installation hint to avoid switching
/// between independent emulator save/config directories.
pub(crate) fn detected_launchers(platform: EmulatorPlatform) -> Result<Vec<EmulatorLauncher>> {
    let mut launchers: Vec<_> = find_appimages(platform)
        .into_iter()
        .map(|path| EmulatorLauncher::AppImage { path })
        .collect();
    if let Some(command) = platform
        .native_command()
        .filter(|command| which::which(command).is_ok())
    {
        launchers.push(EmulatorLauncher::Native { command });
    }
    if let Some(app_id) = platform.flatpak_id()
        && is_flatpak_app_installed(app_id)?
    {
        launchers.push(EmulatorLauncher::Flatpak { app_id });
    }
    Ok(launchers)
}

#[derive(Clone)]
struct LauncherItem {
    platform: EmulatorPlatform,
    launcher: EmulatorLauncher,
}

impl FzfSelectable for LauncherItem {
    fn fzf_display_text(&self) -> String {
        let (icon, color, label) = match &self.launcher {
            EmulatorLauncher::Native { command } => (
                NerdFont::Terminal,
                colors::BLUE,
                format!("Native: {command}"),
            ),
            EmulatorLauncher::Flatpak { app_id } => (
                NerdFont::Package,
                colors::LAVENDER,
                format!("Flatpak: {app_id}"),
            ),
            EmulatorLauncher::AppImage { path } => (
                NerdFont::Code,
                colors::PEACH,
                format!("AppImage: {}", path.display()),
            ),
        };
        format!("{} {label}", format_icon_colored(icon, color))
    }
    fn fzf_key(&self) -> String {
        crate::menu_utils::default_fzf_key(&self.fzf_display_text())
    }
    fn fzf_preview(&self) -> FzfPreview {
        super::presentation::installation_preview(self.platform, &self.launcher)
    }
}

fn select_launcher(
    platform: EmulatorPlatform,
    context: Option<&LaunchCommandBuilderContext>,
    save_sources: &[EmulatorSaveSource],
) -> Result<Option<EmulatorLauncher>> {
    let mut launchers = detected_launchers(platform)?;
    if let Some((existing_platform, launcher)) =
        context.and_then(|ctx| ctx.emulator_launcher.as_ref())
        && *existing_platform == platform
        && let EmulatorLauncher::AppImage { path } = launcher
        && crate::common::TildePath::from_str(&path.to_string_lossy())
            .as_path()
            .is_file()
        && !launchers.contains(launcher)
    {
        launchers.insert(0, launcher.clone());
    }
    let save_sources = match context.and_then(|ctx| ctx.discovery_hint.as_ref()) {
        Some(DiscoveryLaunchHint::Emulator {
            platform: hinted_platform,
            source,
            ..
        }) if *hinted_platform == platform => std::slice::from_ref(source),
        _ => save_sources,
    };
    if !save_sources.is_empty() {
        launchers.retain(|launcher| save_sources.iter().any(|source| source.matches(launcher)));
        if launchers.is_empty() && !save_sources.contains(&EmulatorSaveSource::Native) {
            FzfWrapper::message(&format!(
                "Install the {} Flatpak to use these discovered saves: flatpak install flathub {}",
                platform.name(),
                platform.flatpak_id().unwrap_or_default()
            ))?;
            return Ok(None);
        }
    }
    match launchers.as_slice() {
        [] => {
            if platform == EmulatorPlatform::DuckStation {
                return super::duckstation::select_or_download()
                    .map(|path| path.map(|path| EmulatorLauncher::AppImage { path }));
            }
            super::prompts::select_appimage_manually(platform.name())
                .map(|path| path.map(|path| EmulatorLauncher::AppImage { path }))
        }
        [launcher] => Ok(Some(launcher.clone())),
        _ => match FzfWrapper::builder()
            .gamepad_navigation(true)
            .prompt(platform.name())
            .header("Select emulator installation")
            .items(
                launchers
                    .into_iter()
                    .map(|launcher| LauncherItem { platform, launcher })
                    .collect::<Vec<_>>(),
            )
            .select_one()?
        {
            DialogOutcome::Submitted(item) => Ok(Some(item.launcher)),
            DialogOutcome::Cancelled => Ok(None),
        },
    }
}

pub(super) fn build_command(
    platform: EmulatorPlatform,
    context: Option<&LaunchCommandBuilderContext>,
) -> Result<Option<LaunchCommandSpec>> {
    build_with_rom_suggestions(platform, context, None)
}

/// A recognized save path opens Switch setup. An unrecognized path uses the
/// caller's regular launch command builder.
pub(super) fn build_switch_launch_from_save(
    save_path: &Path,
) -> Result<Option<DialogOutcome<LaunchCommand>>> {
    let Some(candidates) = switch::rom_candidates_for_save(save_path) else {
        return Ok(None);
    };
    let switch::SaveRomCandidates {
        platform,
        title_id,
        matching,
        other,
    } = candidates;
    let hint = DiscoveryLaunchHint::Emulator {
        platform,
        source: EmulatorSaveSource::Native,
        game: match matching.as_slice() {
            [rom] => Some(rom.clone()),
            _ => None,
        },
    };
    if let Some(command) = hint.prefilled_command()? {
        match FzfWrapper::builder()
            .gamepad_navigation(true)
            .confirm(&format!(
                "Found a {} ROM for save title ID {title_id}.\n\n{command}\n\nUse this launch command?",
                platform.name()
            ))
            .confirm_dialog()?
        {
            ConfirmResult::Yes => return Ok(Some(DialogOutcome::Submitted(command))),
            ConfirmResult::Cancelled => return Ok(Some(DialogOutcome::Cancelled)),
            ConfirmResult::No => {}
        }
    }

    let mut context = LaunchCommandBuilderContext::default();
    context.add_discovery_hint(Some(&hint));
    let suggestions = if matching.is_empty() { other } else { matching };
    let command = build_with_rom_suggestions(platform, Some(&context), Some(suggestions))?
        .map(super::apply_launch_wrappers)
        .transpose()?
        .map(LaunchCommandSpec::into_launch_command);
    Ok(Some(match command {
        Some(command) => DialogOutcome::Submitted(command),
        None => DialogOutcome::Cancelled,
    }))
}

pub(super) fn build_pcsx2_launch_from_save(
    save_path: &Path,
) -> Result<Option<DialogOutcome<LaunchCommand>>> {
    let installations = super::pcsx2::installations_for_saves(save_path);
    if installations.is_empty() {
        return Ok(None);
    }

    let platform = EmulatorPlatform::Pcsx2;
    let sources: Vec<_> = installations.iter().map(|install| install.source).collect();
    let Some(launcher) = select_launcher(platform, None, &sources)? else {
        return Ok(Some(DialogOutcome::Cancelled));
    };
    let installation = installations
        .iter()
        .find(|install| install.source.matches(&launcher))
        .context("The selected PCSX2 installation does not use this memory-card directory")?;
    let roms = super::discovery::pcsx2::game_files(installation);
    let command = build_with_launcher(platform, launcher, None, Some(roms))?
        .map(super::apply_launch_wrappers)
        .transpose()?
        .map(LaunchCommandSpec::into_launch_command);
    Ok(Some(match command {
        Some(command) => DialogOutcome::Submitted(command),
        None => DialogOutcome::Cancelled,
    }))
}

fn build_with_rom_suggestions(
    platform: EmulatorPlatform,
    context: Option<&LaunchCommandBuilderContext>,
    suggested_roms: Option<Vec<PathBuf>>,
) -> Result<Option<LaunchCommandSpec>> {
    let Some(launcher) = select_launcher(platform, context, &[])? else {
        return Ok(None);
    };
    build_with_launcher(platform, launcher, context, suggested_roms)
}

fn build_with_launcher(
    platform: EmulatorPlatform,
    launcher: EmulatorLauncher,
    context: Option<&LaunchCommandBuilderContext>,
    suggested_roms: Option<Vec<PathBuf>>,
) -> Result<Option<LaunchCommandSpec>> {
    let mut prompt = FileSelectionPrompt::game_file(
        format!("Select {} game file", platform.system_name()),
        format!(
            "Select a game file ({})",
            format_valid_extensions(platform.extensions())
        ),
    );
    if let Some(path) = context.and_then(|ctx| ctx.executable_path.as_ref()) {
        prompt = prompt.start_path(path);
    }
    if let Some(roms) = suggested_roms {
        prompt = prompt.suggested_paths(roms);
    } else if matches!(platform, EmulatorPlatform::Eden | EmulatorPlatform::Lichii) {
        prompt = prompt.suggested_paths(switch::collect_configured_rom_files(platform));
    }
    let Some(game) = select_file_with_validation(prompt, |path| {
        validate_game_file(path, platform.name(), platform.extensions())?;
        if platform == EmulatorPlatform::Pcsx2 && has_valid_extension(path, &["chd"]) {
            validate_chd(path)?;
        }
        Ok(())
    })?
    else {
        return Ok(None);
    };
    let batch_mode = if platform.supports_batch_mode() {
        match FzfWrapper::confirm(&format!(
            "{} Use {} batch mode?",
            char::from(NerdFont::Terminal),
            platform.name()
        ))? {
            ConfirmResult::Yes => true,
            ConfirmResult::No => false,
            ConfirmResult::Cancelled => return Ok(None),
        }
    } else {
        false
    };
    let Some(fullscreen) = ask_fullscreen()? else {
        return Ok(None);
    };
    confirm_value(launch_command(
        platform,
        launcher,
        &game,
        EmulatorOptions {
            batch_mode,
            fullscreen,
            ..Default::default()
        },
    ))
}

pub(crate) fn launch_command(
    platform: EmulatorPlatform,
    launcher: EmulatorLauncher,
    game: &Path,
    options: EmulatorOptions,
) -> LaunchCommandSpec {
    LaunchCommandSpec {
        wrappers: Default::default(),
        kind: LaunchCommandKind::Emulator(EmulatorLaunchCommand {
            platform,
            launcher,
            game: game.to_path_buf(),
            options,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_choices_keep_previews_with_their_full_identity() {
        let platform = EmulatorPlatform::DuckStation;
        for (launcher, identity) in [
            (
                EmulatorLauncher::AppImage {
                    path: "/emulators/Player's DuckStation.AppImage".into(),
                },
                "/emulators/Player's DuckStation.AppImage",
            ),
            (
                EmulatorLauncher::Native {
                    command: "duckstation-qt",
                },
                "duckstation-qt",
            ),
            (
                EmulatorLauncher::Flatpak {
                    app_id: "org.duckstation.DuckStation",
                },
                "org.duckstation.DuckStation",
            ),
        ] {
            let item = LauncherItem { platform, launcher };
            let FzfPreview::Text(preview) = item.fzf_preview() else {
                panic!("Every installation choice needs a preview");
            };
            assert!(preview.contains("DuckStation"));
            assert!(preview.contains(identity));
            assert!(item.fzf_display_text().contains(identity));
            assert!(!item.fzf_key().contains('\x1b'));
        }
    }
}
