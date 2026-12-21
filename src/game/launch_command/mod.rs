mod detect;
mod emulator;
mod parse;
pub(crate) mod preview;
mod render;
mod tests;

use std::fmt::{self, Display};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A launch command exactly as stored in configuration.
///
/// The shell string is the single source of truth: it is serialized and
/// executed verbatim. Recognition is available through [`Self::parsed`] for
/// previews, presets, and dependency checks, but never changes execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    raw: String,
}

/// Best-effort structured interpretation of a launch command.
///
/// This exists for the builder, presets, and metadata. It is not authoritative:
/// callers editing a command should produce a new [`LaunchCommand`] shell
/// string, and unrecognized parts must remain in the raw command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommandSpec {
    pub wrappers: LaunchWrappers,
    pub kind: LaunchCommandKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchWrappers {
    pub gamemode: bool,
    pub gamescope: Option<GamescopeOptions>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GamescopeOptions {
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchCommandKind {
    Manual { command: String },
    Steam(SteamLaunchCommand),
    Wine(WineLaunchCommand),
    Emulator(EmulatorLaunchCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamLaunchCommand {
    pub app_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WineLaunchCommand {
    pub runner: WineRunner,
    pub prefix: Option<PathBuf>,
    pub proton: ProtonSelection,
    pub executable: PathBuf,
    pub working_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WineRunner {
    #[default]
    UmuRun,
    Wine,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProtonSelection {
    GeProtonLatest,
    #[default]
    UmuProtonLatest,
    Custom(PathBuf),
}

impl ProtonSelection {
    pub fn from_env_value(value: &str) -> Self {
        match value {
            "" => Self::UmuProtonLatest,
            "GE-Proton" => Self::GeProtonLatest,
            other => Self::Custom(PathBuf::from(other)),
        }
    }

    pub fn to_env_value(&self) -> Option<String> {
        match self {
            ProtonSelection::UmuProtonLatest => None,
            ProtonSelection::GeProtonLatest => Some("GE-Proton".to_string()),
            ProtonSelection::Custom(path) => Some(path.to_string_lossy().into_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulatorLaunchCommand {
    pub platform: EmulatorPlatform,
    pub launcher: EmulatorLauncher,
    pub game: PathBuf,
    pub options: EmulatorOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorPlatform {
    Dolphin,
    Eden,
    Lichii,
    Azahar,
    Mgba,
    Pcsx2,
    DuckStation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmulatorLauncher {
    Flatpak { app_id: &'static str },
    Native { command: &'static str },
    AppImage { path: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmulatorOptions {
    pub fullscreen: bool,
    pub batch_mode: bool,
    pub data_path: Option<PathBuf>,
    pub game_config: Option<PathBuf>,
}

impl LaunchCommand {
    pub fn from_shell(raw: impl Into<String>) -> Self {
        Self { raw: raw.into() }
    }

    pub fn manual(command: impl Into<String>) -> Self {
        Self::from_shell(command)
    }

    pub fn executable(path: &Path) -> Self {
        Self::from_shell(render::shell_escape(&path.to_string_lossy()))
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }

    pub fn to_shell_command(&self) -> &str {
        &self.raw
    }

    pub fn parsed(&self) -> LaunchCommandSpec {
        parse::parse_launch_command(self.as_str())
    }
}

impl LaunchCommandSpec {
    pub fn manual(command: impl Into<String>) -> Self {
        Self {
            wrappers: LaunchWrappers::default(),
            kind: LaunchCommandKind::Manual {
                command: command.into(),
            },
        }
    }

    pub fn executable(path: &Path) -> Self {
        Self::manual(render::shell_escape(&path.to_string_lossy()))
    }

    pub fn to_shell_command(&self) -> String {
        render::render_to_shell_command(self)
    }

    pub fn into_launch_command(self) -> LaunchCommand {
        LaunchCommand::from_shell(self.to_shell_command())
    }
}

impl Display for LaunchCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

impl Display for LaunchCommandSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_shell_command())
    }
}

impl Serialize for LaunchCommand {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.raw)
    }
}

impl<'de> Deserialize<'de> for LaunchCommand {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_shell(raw))
    }
}

impl FromStr for LaunchCommand {
    type Err = std::convert::Infallible;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Ok(Self::from_shell(input))
    }
}
