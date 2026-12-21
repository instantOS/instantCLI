use std::collections::BTreeMap;
use std::path::PathBuf;

use super::detect::matches_flatpak_app;
use super::{
    EmulatorLaunchCommand, EmulatorLauncher, EmulatorOptions, EmulatorPlatform, GamescopeOptions,
    LaunchCommandKind, LaunchCommandSpec, LaunchWrappers, ProtonSelection, SteamLaunchCommand,
    WineLaunchCommand, WineRunner,
};

/// Best-effort interpretation of a raw shell command.
///
/// Failure to recognize a command returns a `Manual` spec carrying the
/// original text. Callers must never use this view as the executed command.
pub fn parse_launch_command(input: &str) -> LaunchCommandSpec {
    let Ok(tokens) = shell_words::split(input) else {
        return LaunchCommandSpec::manual(input);
    };

    let mut remaining = tokens.as_slice();
    let mut working_dir: Option<PathBuf> = None;

    // Builder-generated Wine commands start with `cd -- <dir> && ...`.
    if remaining.first().map(String::as_str) == Some("cd") {
        let mut index = 1;
        if remaining.get(index).map(String::as_str) == Some("--") {
            index += 1;
        }
        if let (Some(directory), Some(operator)) = (remaining.get(index), remaining.get(index + 1))
            && operator == "&&"
        {
            working_dir = Some(PathBuf::from(directory));
            remaining = &remaining[index + 2..];
        }
    }

    let mut env = BTreeMap::new();
    while let Some((key, value)) = parse_env_assignment(remaining.first()) {
        env.insert(key.to_string(), value.to_string());
        remaining = &remaining[1..];
    }

    let mut wrappers = LaunchWrappers::default();
    loop {
        match remaining.first().map(String::as_str) {
            Some("gamemoderun") if !wrappers.gamemode => {
                wrappers.gamemode = true;
                remaining = &remaining[1..];
            }
            Some("gamescope") if wrappers.gamescope.is_none() => {
                let Some(separator_idx) = remaining.iter().position(|token| token == "--") else {
                    return LaunchCommandSpec::manual(input);
                };
                wrappers.gamescope = Some(GamescopeOptions {
                    options: remaining[1..separator_idx].to_vec(),
                });
                remaining = &remaining[separator_idx + 1..];
            }
            _ => break,
        }
    }

    let kind = parse_manual_bash_command(remaining)
        .map(|command| LaunchCommandKind::Manual { command })
        .or_else(|| parse_steam_command(remaining))
        .or_else(|| parse_wine_command(remaining, &env, working_dir.as_ref()))
        .or_else(|| parse_emulator_command(remaining));

    match kind {
        Some(kind @ LaunchCommandKind::Wine(_)) => LaunchCommandSpec { wrappers, kind },
        // A leading `cd` is only representable in the structured Wine view.
        // Preserve any other prefixed command verbatim as a manual command.
        Some(_) if working_dir.is_some() => LaunchCommandSpec::manual(input),
        Some(kind) => LaunchCommandSpec { wrappers, kind },
        None if wrappers != LaunchWrappers::default() && working_dir.is_none() => {
            LaunchCommandSpec {
                wrappers,
                kind: LaunchCommandKind::Manual {
                    command: join_shell_words(remaining),
                },
            }
        }
        None => LaunchCommandSpec::manual(input),
    }
}

fn parse_manual_bash_command(tokens: &[String]) -> Option<String> {
    if tokens.len() == 3 && tokens[0] == "bash" && tokens[1] == "-lc" {
        return Some(tokens[2].clone());
    }
    None
}

fn parse_steam_command(tokens: &[String]) -> Option<LaunchCommandKind> {
    match tokens {
        [steam, uri] if steam == "steam" => {
            let app_id = uri.strip_prefix("steam://rungameid/")?.parse().ok()?;
            Some(LaunchCommandKind::Steam(SteamLaunchCommand { app_id }))
        }
        [steam, applaunch, app_id] if steam == "steam" && applaunch == "-applaunch" => {
            Some(LaunchCommandKind::Steam(SteamLaunchCommand {
                app_id: app_id.parse().ok()?,
            }))
        }
        _ => None,
    }
}

fn parse_wine_command(
    tokens: &[String],
    env: &BTreeMap<String, String>,
    working_dir: Option<&PathBuf>,
) -> Option<LaunchCommandKind> {
    let command = tokens.first()?;
    let executable = tokens.get(1)?;
    if tokens.len() != 2 {
        return None;
    }

    let runner = match command.as_str() {
        "umu-run" => WineRunner::UmuRun,
        "wine" => WineRunner::Wine,
        _ => return None,
    };

    if matches!(runner, WineRunner::Wine) && env.contains_key("PROTONPATH") {
        return None;
    }

    Some(LaunchCommandKind::Wine(WineLaunchCommand {
        runner,
        prefix: env.get("WINEPREFIX").map(PathBuf::from),
        proton: match runner {
            WineRunner::UmuRun => env
                .get("PROTONPATH")
                .map(|value| ProtonSelection::from_env_value(value))
                .unwrap_or_default(),
            WineRunner::Wine => ProtonSelection::UmuProtonLatest,
        },
        executable: PathBuf::from(executable),
        working_dir: working_dir.cloned(),
    }))
}

fn parse_emulator_command(tokens: &[String]) -> Option<LaunchCommandKind> {
    for platform in EmulatorPlatform::ALL {
        let parsed = if let Some(app_id) = platform.flatpak_id()
            && let Some(tail) = matches_flatpak_app(tokens, app_id)
        {
            Some((EmulatorLauncher::Flatpak { app_id }, tail))
        } else if let Some(command) = platform.native_command()
            && tokens.first().is_some_and(|token| token == command)
        {
            Some((EmulatorLauncher::Native { command }, &tokens[1..]))
        } else {
            tokens
                .first()
                .filter(|path| platform.matches_appimage(std::path::Path::new(path)))
                .map(|path| {
                    (
                        EmulatorLauncher::AppImage {
                            path: PathBuf::from(path),
                        },
                        &tokens[1..],
                    )
                })
        };
        if let Some((launcher, tail)) = parsed {
            return match platform {
                EmulatorPlatform::Dolphin => parse_dolphin(launcher, tail),
                EmulatorPlatform::Eden | EmulatorPlatform::Lichii => {
                    parse_switch(platform, launcher, tail)
                }
                EmulatorPlatform::Azahar => parse_azahar(launcher, tail),
                EmulatorPlatform::Mgba => parse_mgba(launcher, tail),
                EmulatorPlatform::Pcsx2 => parse_pcsx2(launcher, tail),
                EmulatorPlatform::DuckStation => parse_duckstation(launcher, tail),
            };
        }
    }
    None
}

fn parse_dolphin(launcher: EmulatorLauncher, tail: &[String]) -> Option<LaunchCommandKind> {
    let mut batch_mode = false;
    let mut fullscreen = false;
    let mut game = None;
    let mut idx = 0;
    while idx < tail.len() {
        match tail[idx].as_str() {
            "-b" => {
                batch_mode = true;
                idx += 1;
            }
            "-f" => {
                fullscreen = true;
                idx += 1;
            }
            "-e" => {
                game = Some(PathBuf::from(tail.get(idx + 1)?.clone()));
                idx += 2;
            }
            _ => return None,
        }
    }
    Some(LaunchCommandKind::Emulator(EmulatorLaunchCommand {
        platform: EmulatorPlatform::Dolphin,
        launcher,
        game: game?,
        options: EmulatorOptions {
            fullscreen,
            batch_mode,
            ..Default::default()
        },
    }))
}

fn parse_switch(
    platform: EmulatorPlatform,
    launcher: EmulatorLauncher,
    tail: &[String],
) -> Option<LaunchCommandKind> {
    let mut fullscreen = false;
    let mut game = None;
    let mut idx = 0;
    while idx < tail.len() {
        match tail[idx].as_str() {
            "-f" | "--fullscreen" => {
                fullscreen = true;
                idx += 1;
            }
            "-g" | "--game" => {
                game = Some(PathBuf::from(tail.get(idx + 1)?.clone()));
                idx += 2;
            }
            path if platform == EmulatorPlatform::Lichii
                && game.is_none()
                && !path.starts_with('-') =>
            {
                game = Some(PathBuf::from(path));
                idx += 1;
            }
            _ => return None,
        }
    }
    Some(LaunchCommandKind::Emulator(EmulatorLaunchCommand {
        platform,
        launcher,
        game: game?,
        options: EmulatorOptions {
            fullscreen,
            batch_mode: false,
            ..Default::default()
        },
    }))
}

fn parse_azahar(launcher: EmulatorLauncher, tail: &[String]) -> Option<LaunchCommandKind> {
    parse_separator_platform(EmulatorPlatform::Azahar, launcher, tail, "-f")
}

fn parse_pcsx2(launcher: EmulatorLauncher, tail: &[String]) -> Option<LaunchCommandKind> {
    let mut filtered = Vec::new();
    let mut data_path = None;
    let mut game_config = None;
    let mut index = 0;
    while index < tail.len() {
        match tail[index].as_str() {
            "-datapath" | "-gamecfg" => {
                let value = PathBuf::from(tail.get(index + 1)?);
                let target = if tail[index] == "-datapath" {
                    &mut data_path
                } else {
                    &mut game_config
                };
                if target.is_some() {
                    return None;
                }
                *target = Some(value);
                index += 2;
            }
            "--" => {
                filtered.extend_from_slice(&tail[index..]);
                break;
            }
            _ => {
                filtered.push(tail[index].clone());
                index += 1;
            }
        }
    }
    let mut parsed =
        parse_separator_platform(EmulatorPlatform::Pcsx2, launcher, &filtered, "-fullscreen")?;
    if let LaunchCommandKind::Emulator(emulator) = &mut parsed {
        emulator.options.data_path = data_path;
        emulator.options.game_config = game_config;
    }
    Some(parsed)
}

fn parse_duckstation(launcher: EmulatorLauncher, tail: &[String]) -> Option<LaunchCommandKind> {
    parse_separator_platform(EmulatorPlatform::DuckStation, launcher, tail, "-fullscreen")
}

fn parse_separator_platform(
    platform: EmulatorPlatform,
    launcher: EmulatorLauncher,
    tail: &[String],
    fullscreen_flag: &str,
) -> Option<LaunchCommandKind> {
    let mut batch_mode = false;
    let mut fullscreen = false;
    let mut game = None;
    let mut idx = 0;
    while idx < tail.len() {
        match tail[idx].as_str() {
            "-batch" => {
                batch_mode = true;
                idx += 1;
            }
            flag if flag == fullscreen_flag => {
                fullscreen = true;
                idx += 1;
            }
            "--" => {
                game = Some(PathBuf::from(tail.get(idx + 1)?.clone()));
                idx += 2;
                if idx != tail.len() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(LaunchCommandKind::Emulator(EmulatorLaunchCommand {
        platform,
        launcher,
        game: game?,
        options: EmulatorOptions {
            fullscreen,
            batch_mode,
            ..Default::default()
        },
    }))
}

fn parse_mgba(launcher: EmulatorLauncher, tail: &[String]) -> Option<LaunchCommandKind> {
    let mut fullscreen = false;
    let mut game = None;
    let mut idx = 0;
    while idx < tail.len() {
        match tail[idx].as_str() {
            "-f" => {
                fullscreen = true;
                idx += 1;
            }
            value if game.is_none() => {
                game = Some(PathBuf::from(value));
                idx += 1;
                if idx != tail.len() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(LaunchCommandKind::Emulator(EmulatorLaunchCommand {
        platform: EmulatorPlatform::Mgba,
        launcher,
        game: game?,
        options: EmulatorOptions {
            fullscreen,
            batch_mode: false,
            ..Default::default()
        },
    }))
}

fn parse_env_assignment(token: Option<&String>) -> Option<(&str, &str)> {
    let token = token?;
    let eq_idx = token.find('=')?;
    let key = &token[..eq_idx];
    if key.is_empty()
        || !key
            .chars()
            .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some((key, &token[eq_idx + 1..]))
}

fn join_shell_words(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|token| super::render::shell_escape(token))
        .collect::<Vec<_>>()
        .join(" ")
}
