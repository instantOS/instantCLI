use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::game::launch_command::{
    EmulatorLaunchCommand, EmulatorLauncher, LaunchCommandKind, ProtonSelection, WineRunner,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LauncherTool {
    WineCfg {
        prefix: PathBuf,
        proton: Option<ProtonSelection>,
    },
    Winetricks(PathBuf),
    SteamProperties(u32),
    Emulator(EmulatorLaunchCommand),
}

impl LauncherTool {
    pub(super) fn for_launch(kind: LaunchCommandKind) -> Vec<Self> {
        match kind {
            LaunchCommandKind::Manual { .. } => vec![],
            LaunchCommandKind::Steam(steam) => vec![Self::SteamProperties(steam.app_id)],
            LaunchCommandKind::Emulator(emu) => vec![Self::Emulator(emu)],
            LaunchCommandKind::Wine(wine) => {
                // Shell parsing doesn't resolve variables or paths relative to a leading cd.
                let Some(prefix) = wine.prefix else {
                    return vec![];
                };
                if !prefix.is_absolute()
                    || prefix.to_string_lossy().contains(['$', '`'])
                    || wine
                        .proton
                        .to_env_value()
                        .is_some_and(|p| p.starts_with('~') || p.contains(['$', '`']))
                {
                    return vec![];
                }
                // umu-run requires a verb for winetricks. Never use host Wine on a Proton prefix.
                if wine.runner == WineRunner::Wine && which::which("winetricks").is_ok() {
                    vec![
                        Self::WineCfg {
                            prefix: prefix.clone(),
                            proton: None,
                        },
                        Self::Winetricks(prefix),
                    ]
                } else {
                    vec![Self::WineCfg {
                        prefix,
                        proton: (wine.runner == WineRunner::UmuRun).then_some(wine.proton),
                    }]
                }
            }
        }
    }

    pub(super) fn key(&self) -> &'static str {
        match self {
            Self::WineCfg { .. } => "winecfg",
            Self::Winetricks(_) => "winetricks",
            Self::SteamProperties(_) => "steam-properties",
            Self::Emulator(_) => "open-emulator",
        }
    }

    pub(super) fn title(&self) -> String {
        match self {
            Self::WineCfg { .. } => "Open Wine configuration".into(),
            Self::Winetricks(_) => "Open Winetricks".into(),
            Self::SteamProperties(_) => "Open Steam properties".into(),
            Self::Emulator(emu) => format!("Open {}", emu.platform.name()),
        }
    }

    pub(super) fn description(&self) -> String {
        match self {
            Self::WineCfg { prefix, .. } | Self::Winetricks(prefix) => {
                let purpose = if matches!(self, Self::Winetricks(_)) {
                    "Install components or change settings with Winetricks."
                } else {
                    "Change Windows compatibility settings with winecfg."
                };
                format!(
                    "{purpose}\n\nChanges affect every game using this prefix.\n{}",
                    prefix.display()
                )
            }
            Self::SteamProperties(id) => {
                format!("Manage launch options and compatibility in Steam for app {id}.")
            }
            Self::Emulator(emu) => format!(
                "Open {} without loading the game. Emulator settings may affect other games.",
                emu.platform.name()
            ),
        }
    }

    // Only pass launcher settings. Omit the game, fullscreen, batch mode and performance wrappers.
    fn command(&self) -> Command {
        match self {
            Self::SteamProperties(id) => {
                let mut cmd = Command::new("steam");
                cmd.arg(format!("steam://gameproperties/{id}"));
                cmd
            }
            Self::WineCfg { prefix, .. } | Self::Winetricks(prefix) => {
                let mut cmd = if let Self::WineCfg {
                    proton: Some(proton),
                    ..
                } = self
                {
                    let mut cmd = Command::new("umu-run");
                    cmd.arg("winecfg");
                    if let Some(value) = proton.to_env_value() {
                        cmd.env("PROTONPATH", value);
                    }
                    cmd
                } else {
                    Command::new(self.key())
                };
                cmd.env("WINEPREFIX", prefix);
                cmd
            }
            Self::Emulator(emu) => {
                let mut cmd = match &emu.launcher {
                    EmulatorLauncher::Native { command } => Command::new(command),
                    EmulatorLauncher::AppImage { path } => Command::new(path),
                    EmulatorLauncher::Flatpak { app_id } => {
                        let mut cmd = Command::new("flatpak");
                        cmd.args(["run", app_id]);
                        cmd
                    }
                };
                if let Some(path) = &emu.options.data_path {
                    cmd.arg("-datapath").arg(path);
                }
                cmd
            }
        }
    }

    pub(super) fn run(&self) -> Result<()> {
        let mut cmd = self.command();
        let program = cmd.get_program().to_string_lossy().into_owned();
        let status = cmd
            .status()
            .with_context(|| format!("Could not start {program}"))?;
        ensure!(status.success(), "{program} returned {status}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::launch_command::LaunchCommand;
    use std::ffi::OsStr;

    fn tools(raw: &str) -> Vec<LauncherTool> {
        LauncherTool::for_launch(LaunchCommand::from_shell(raw).parsed().kind)
    }

    #[test]
    fn proton_keeps_prefix_and_runner_without_launching_game() {
        let actions = tools(
            "cd -- /games && WINEPREFIX='/my prefix' PROTONPATH=GE-Proton gamemoderun gamescope -f -- umu-run game.exe",
        );
        assert_eq!(actions.len(), 1);
        let cmd = actions[0].command();
        assert_eq!(cmd.get_program(), "umu-run");
        assert!(cmd.get_args().eq(["winecfg"]));
        assert!(cmd.get_envs().eq([
            (OsStr::new("PROTONPATH"), Some(OsStr::new("GE-Proton"))),
            (OsStr::new("WINEPREFIX"), Some(OsStr::new("/my prefix"))),
        ]));
    }

    #[test]
    #[serial_test::serial]
    fn native_tools_target_the_same_prefix() -> Result<()> {
        use crate::dot::test_util::EnvGuard;
        use std::os::unix::fs::PermissionsExt;

        let bin = tempfile::tempdir()?;
        let _path = EnvGuard::set("PATH", bin.path());
        let raw = "WINEPREFIX='/games/test prefix' wine game.exe";
        assert_eq!(tools(raw).len(), 1);
        for program in ["winecfg", "winetricks"] {
            let path = bin.path().join(program);
            std::fs::write(
                &path,
                "#!/bin/sh\n[ \"$WINEPREFIX\" = '/games/test prefix' ] && [ \"$#\" = 0 ]\n",
            )?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
        }
        let actions = tools(raw);
        assert!(
            actions
                .iter()
                .map(LauncherTool::key)
                .eq(["winecfg", "winetricks"])
        );
        for action in actions {
            action.run()?;
        }
        Ok(())
    }

    #[test]
    fn skips_manual_commands_and_ambiguous_prefixes() {
        for raw in [
            "./play",
            "wine game.exe",
            "WINEPREFIX=$HOME/test wine game.exe",
            "WINEPREFIX=relative umu-run game.exe",
        ] {
            assert!(tools(raw).is_empty());
        }
    }

    #[test]
    fn steam_targets_properties() {
        let cmd = tools("steam -applaunch 42")[0].command();
        assert_eq!(cmd.get_program(), "steam");
        assert!(cmd.get_args().eq(["steam://gameproperties/42"]));
    }

    #[test]
    fn emulator_opens_ui_with_configured_data_directory() {
        let cmd = tools(
            "flatpak run net.pcsx2.PCSX2 -datapath '/my data' -batch -fullscreen -- disc.iso",
        )[0]
        .command();
        assert_eq!(cmd.get_program(), "flatpak");
        assert!(
            cmd.get_args()
                .eq(["run", "net.pcsx2.PCSX2", "-datapath", "/my data"])
        );
        for launcher in ["dolphin-emu", "/apps/Dolphin.AppImage"] {
            let cmd = tools(&format!("{launcher} -b -e disc.iso"))[0].command();
            assert_eq!(cmd.get_program(), launcher);
            assert_eq!(cmd.get_args().len(), 0);
        }
    }
}
