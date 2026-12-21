#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::*;

    #[test]
    fn serializes_spec_with_wrappers() {
        let command = LaunchCommandSpec {
            wrappers: LaunchWrappers {
                gamemode: true,
                gamescope: Some(GamescopeOptions {
                    options: vec!["-f".to_string(), "-h".to_string(), "1080".to_string()],
                }),
            },
            kind: LaunchCommandKind::Emulator(EmulatorLaunchCommand {
                platform: EmulatorPlatform::Eden,
                launcher: EmulatorLauncher::AppImage {
                    path: PathBuf::from("~/AppImages/eden.AppImage"),
                },
                game: PathBuf::from("/roms/Zelda.xci"),
                options: EmulatorOptions {
                    fullscreen: true,
                    batch_mode: false,
                    ..Default::default()
                },
            }),
        };

        assert_eq!(
            command.to_string(),
            "gamemoderun gamescope -f -h 1080 -- '~/AppImages/eden.AppImage' -f -g /roms/Zelda.xci"
        );
    }

    #[test]
    fn raw_commands_are_preserved_verbatim() {
        for raw in [
            "DXVK_HUD=1 WINEPREFIX=... umu-run /games/Game64.exe",
            "WINEPREFIX=... umu-run /games/Game64.exe --some-flag",
            "gamemoderun mangohud umu-run /games/Game64.exe",
            "pcsx2-qt --unknown-flag '/games/God of War.iso' | tee /tmp/log",
            "cd '/games/My Game' && ./start.sh --fullscreen",
            "FOO=bar bash -lc 'echo hi && sleep 1'",
        ] {
            let command = LaunchCommand::from_shell(raw);
            assert_eq!(command.as_str(), raw);
            assert_eq!(command.to_string(), raw);
            assert_eq!(command.to_shell_command(), raw);

            let serialized = serde_json::to_string(&command).unwrap();
            let decoded: LaunchCommand = serde_json::from_str(&serialized).unwrap();
            assert_eq!(decoded.as_str(), raw);
        }
    }

    #[test]
    fn deserializes_known_eden_command_into_metadata_only() {
        let raw = "gamemoderun gamescope -W 1280 -- '~/Applications/eden.AppImage' -f -g '/games/Test.xci'";
        let command = LaunchCommand::from_shell(raw);
        let parsed = command.parsed();

        assert!(parsed.wrappers.gamemode);
        assert_eq!(
            parsed.wrappers.gamescope,
            Some(GamescopeOptions {
                options: vec!["-W".to_string(), "1280".to_string()]
            })
        );
        assert!(matches!(
            parsed.kind,
            LaunchCommandKind::Emulator(EmulatorLaunchCommand {
                platform: EmulatorPlatform::Eden,
                ..
            })
        ));
        assert_eq!(command.as_str(), raw);
    }

    #[test]
    fn parses_lichii_positional_launch_command() {
        let raw = "lichii --fullscreen '/games/Test Game.nup'";
        let command = LaunchCommand::from_shell(raw);
        let parsed = command.parsed();
        assert_eq!(
            parsed.kind,
            LaunchCommandKind::Emulator(EmulatorLaunchCommand {
                platform: EmulatorPlatform::Lichii,
                launcher: EmulatorLauncher::Native { command: "lichii" },
                game: "/games/Test Game.nup".into(),
                options: EmulatorOptions {
                    fullscreen: true,
                    ..Default::default()
                },
            })
        );
        // Recognition does not normalize the stored command.
        assert_eq!(command.to_string(), raw);
    }

    #[test]
    fn deserializes_known_dolphin_command() {
        let command = LaunchCommand::from_shell(
            "flatpak run org.DolphinEmu.dolphin-emu -b -f -e '/games/Test.iso'",
        );
        let parsed = command.parsed();
        assert!(matches!(
            parsed.kind,
            LaunchCommandKind::Emulator(EmulatorLaunchCommand {
                platform: EmulatorPlatform::Dolphin,
                ..
            })
        ));
    }

    #[test]
    fn deserializes_known_pcsx2_appimage_command() {
        let command = LaunchCommand::from_shell(
            "'~/Applications/pcsx2-qt.AppImage' -batch -fullscreen -- '/games/Test.iso'",
        );
        let parsed = command.parsed();
        assert!(matches!(
            parsed.kind,
            LaunchCommandKind::Emulator(EmulatorLaunchCommand {
                platform: EmulatorPlatform::Pcsx2,
                ..
            })
        ));
    }

    #[test]
    fn deserializes_known_umu_command() {
        let command = LaunchCommand::from_shell(
            "WINEPREFIX='/prefix dir' PROTONPATH=GE-Proton umu-run '/games/Test.exe'",
        );
        let parsed = command.parsed();
        assert_eq!(
            parsed.kind,
            LaunchCommandKind::Wine(WineLaunchCommand {
                runner: WineRunner::UmuRun,
                prefix: Some(PathBuf::from("/prefix dir")),
                proton: ProtonSelection::GeProtonLatest,
                executable: PathBuf::from("/games/Test.exe"),
                working_dir: None,
            })
        );
    }

    #[test]
    fn parses_builder_working_directory_prefix() {
        let command = LaunchCommand::from_shell(
            "cd -- '/games/My Game' && WINEPREFIX='/prefix dir' umu-run '/games/My Game/Game64.exe'",
        );
        let parsed = command.parsed();
        assert_eq!(
            parsed.kind,
            LaunchCommandKind::Wine(WineLaunchCommand {
                runner: WineRunner::UmuRun,
                prefix: Some(PathBuf::from("/prefix dir")),
                proton: ProtonSelection::UmuProtonLatest,
                executable: PathBuf::from("/games/My Game/Game64.exe"),
                working_dir: Some(PathBuf::from("/games/My Game")),
            })
        );
    }

    #[test]
    fn renders_working_directory_into_wine_command() {
        let command = LaunchCommandSpec {
            wrappers: Default::default(),
            kind: LaunchCommandKind::Wine(WineLaunchCommand {
                runner: WineRunner::UmuRun,
                prefix: Some(PathBuf::from("/prefix dir")),
                proton: ProtonSelection::UmuProtonLatest,
                executable: PathBuf::from("/games/My Game/Game64.exe"),
                working_dir: Some(PathBuf::from("/games/My Game")),
            }),
        };
        assert_eq!(
            command.to_string(),
            "cd -- '/games/My Game' && WINEPREFIX='/prefix dir' umu-run '/games/My Game/Game64.exe'"
        );
        assert_eq!(
            LaunchCommand::from_shell(command.to_string()).parsed(),
            command
        );
    }

    #[test]
    fn structured_wine_edit_round_trips_through_shell() {
        let original_raw = "cd -- '/games/My Game' && WINEPREFIX='/prefix dir' umu-run '/games/My Game/Game64.exe'";
        let original = LaunchCommand::from_shell(original_raw);
        let mut edited_spec = original.parsed();
        edited_spec.wrappers.gamemode = true;
        let LaunchCommandKind::Wine(wine) = &mut edited_spec.kind else {
            panic!("expected recognized Wine command");
        };
        wine.proton = ProtonSelection::GeProtonLatest;

        let edited = edited_spec.clone().into_launch_command();
        assert_eq!(
            edited.as_str(),
            "cd -- '/games/My Game' && WINEPREFIX='/prefix dir' PROTONPATH=GE-Proton gamemoderun umu-run '/games/My Game/Game64.exe'"
        );
        assert_eq!(edited.parsed(), edited_spec);
        assert_eq!(original.as_str(), original_raw);
    }

    #[test]
    fn structured_emulator_edit_round_trips_through_shell() {
        let original_raw = "pcsx2-qt -datapath '/old data' -gamecfg '/settings/game.ini' -batch -- '/games/God of War.iso'";
        let original = LaunchCommand::from_shell(original_raw);
        let mut edited_spec = original.parsed();
        edited_spec.wrappers.gamemode = true;
        let LaunchCommandKind::Emulator(emulator) = &mut edited_spec.kind else {
            panic!("expected recognized emulator command");
        };
        emulator.launcher = EmulatorLauncher::Flatpak {
            app_id: "net.pcsx2.PCSX2",
        };
        emulator.options.fullscreen = true;

        let edited = edited_spec.clone().into_launch_command();
        assert_eq!(
            edited.as_str(),
            "gamemoderun flatpak run net.pcsx2.PCSX2 -datapath '/old data' -gamecfg /settings/game.ini -batch -fullscreen -- '/games/God of War.iso'"
        );
        assert_eq!(edited.parsed(), edited_spec);
        assert_eq!(original.as_str(), original_raw);
    }

    #[test]
    fn deserializes_known_steam_command() {
        let command = LaunchCommand::from_shell("steam steam://rungameid/12345");
        assert_eq!(
            command.parsed().kind,
            LaunchCommandKind::Steam(SteamLaunchCommand { app_id: 12345 })
        );
    }

    #[test]
    fn unrecognized_or_extended_commands_keep_raw_text() {
        for raw in [
            "WINEPREFIX='/prefix dir' umu-run '/games/My Game/Game64.exe' --extra",
            "pcsx2-qt --some-new-flag '/games/God of War.iso'",
            "echo hello",
            "my-wrapper --flag '/games/x.iso'",
        ] {
            let command = LaunchCommand::from_shell(raw);
            assert_eq!(
                command.parsed().kind,
                LaunchCommandKind::Manual {
                    command: raw.into()
                }
            );
            assert_eq!(command.as_str(), raw);
        }
    }

    #[test]
    fn falls_back_to_manual_for_unknown_eden_options() {
        let raw = "'/tmp/Eden.AppImage' --profile foo -g '/games/Test.xci'";
        let command = LaunchCommand::from_shell(raw);

        assert_eq!(
            command.parsed().kind,
            LaunchCommandKind::Manual {
                command: raw.into()
            }
        );
        assert_eq!(command.as_str(), raw);
    }
}
