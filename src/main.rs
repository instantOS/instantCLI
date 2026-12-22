use anyhow::{Context, Result};

mod all_menu;
mod applications;
mod arch;
mod assist;
mod autostart;
mod clip;
mod common;
mod completions;
mod debug;
mod dev;
mod diagnostics;
mod display;
mod doctor;
mod dot;
mod frecency;
mod game;
mod keyhelp;
mod launch;
mod menu;
// Public so the reusable dialog API is not reported as dead code in this binary.
pub mod menu_utils;
mod notify;
mod open;
mod pass;
mod preview;
mod resolvething;
mod restic;
mod scratchpad;
mod self_update;
mod settings;
mod setup;
mod ui;
mod update;
mod video;
mod wallpaper;
mod welcome;

use clap::{CommandFactory, Parser, Subcommand};

/// Helper function to execute a fallible operation with consistent error handling
fn execute_with_error_handling<T>(operation: Result<T>, error_context: &str) -> Result<T> {
    operation.with_context(|| error_context.to_string())
}

use crate::debug::DebugCommands;
use crate::dev::DevCommands;
use crate::doctor::DoctorCommands;
use crate::dot::commands::DotCommands;
use crate::pass::PassCommands;
use crate::resolvething::ResolvethingCommands;
use crate::scratchpad::ScratchpadCommand;
use crate::settings::SettingsCommands;
use crate::welcome::WelcomeCommands;

/// InstantCLI main parser
#[derive(clap::ValueEnum, Clone, Debug)]
enum OutputFormatArg {
    Text,
    Json,
}

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Cli {
    /// Activate debug mode
    #[arg(short, long, global = true)]
    debug: bool,

    /// Custom config file path
    #[arg(short = 'c', long = "config", global = true)]
    config: Option<String>,

    /// Output format for machine-readable integration
    #[arg(long = "output", value_enum, default_value_t = OutputFormatArg::Text, global = true)]
    output: OutputFormatArg,

    /// Disable colored output
    #[arg(long = "no-color", global = true)]
    no_color: bool,

    /// Force menu fallback mode using transient terminal windows
    #[arg(long = "menu-fallback", global = true)]
    menu_fallback: bool,

    /// Internal flag set when restarted with sudo
    #[arg(long, hide = true)]
    internal_privileged_mode: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

pub(crate) fn cli_command() -> clap::Command {
    Cli::command()
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Launch the configured terminal (also available before normal CLI initialization)
    Terminal {
        /// Launcher options followed by -- COMMAND ARG...
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<std::ffi::OsString>,
    },
    /// Choose a display layout using instantmenu
    Display,
    /// Arch Linux installation commands
    #[command(arg_required_else_help = true)]
    Arch {
        /// Print the guide to writing and checking unattended install configs
        #[arg(long)]
        skill: bool,
        #[command(subcommand)]
        command: Option<arch::cli::ArchCommands>,
    },
    /// Dotfile management commands
    Dot {
        #[command(subcommand)]
        command: DotCommands,
    },
    /// Game save management commands
    Game {
        #[command(subcommand)]
        command: game::GameCommands,
    },
    /// Explore and memorize instantWM keybinds
    Keyhelp {
        /// Open keyhelp in a GUI terminal window (uses the default terminal)
        #[arg(long = "gui")]
        gui: bool,
    },
    /// Resolve duplicate files and Syncthing conflicts
    Resolvething {
        #[command(subcommand)]
        command: ResolvethingCommands,
    },
    /// System diagnostics and fixes
    Doctor {
        #[command(subcommand)]
        command: Option<DoctorCommands>,
        /// Maximum number of doctor checks to run concurrently
        #[arg(long = "concurrency", default_value_t = 4, value_parser = clap::value_parser!(usize))]
        concurrency: usize,
    },
    /// Development utilities
    Dev {
        #[command(subcommand)]
        command: DevCommands,
    },
    /// Choose an application to open a file or directory
    Open(open::OpenArgs),
    /// Application launcher
    Launch(launch::LaunchArgs),
    /// Password-store integration backed by `pass`
    Pass {
        /// List available entries instead of opening the interactive picker
        #[arg(long)]
        list: bool,
        /// Open the pass picker in a GUI terminal window
        #[arg(long = "gui", conflicts_with = "list")]
        gui: bool,
        /// Open a compact picker using Instant Menu (no terminal required)
        #[arg(long, conflicts_with_all = ["gui", "list"])]
        instantmenu: bool,
        #[command(subcommand)]
        command: Option<PassCommands>,
    },
    /// Quick assist actions
    Assist {
        /// Use `instantmenu` instead of the built-in chord UI
        #[arg(long = "instantmenu")]
        instantmenu: bool,
        #[command(subcommand)]
        command: Option<assist::AssistCommands>,
    },
    /// Interactive menu commands for shell scripts
    Menu {
        #[command(subcommand)]
        command: menu::MenuCommands,
    },
    /// Notification center
    Notify {
        #[command(subcommand)]
        command: Option<notify::NotifyCommands>,
        /// Open the notification center in a GUI terminal window
        #[arg(long = "gui")]
        gui: bool,
    },
    /// Clipboard history
    Clip {
        #[command(subcommand)]
        command: Option<clip::ClipCommands>,
        /// Open clipboard history in a GUI terminal window
        #[arg(long = "gui")]
        gui: bool,
    },
    /// Internal preview renderer for fzf
    #[command(hide = true)]
    Preview {
        /// Preview identifier
        #[arg(long, value_enum)]
        id: preview::PreviewId,
        /// Optional key for preview context (selection key)
        #[arg(long)]
        key: Option<String>,
        /// Known MIME type for a file preview, avoiding repeat detection
        #[arg(long)]
        mime_type: Option<String>,
    },
    /// Scratchpad terminal management
    Scratchpad {
        #[command(subcommand)]
        command: ScratchpadCommand,
    },
    /// Set up instantOS integrations (window managers, system config)
    Setup {
        #[command(subcommand)]
        command: setup::SetupCommands,
    },
    /// Desktop settings and preferences
    Settings {
        #[command(subcommand)]
        command: Option<SettingsCommands>,
        /// Navigate directly to a specific setting by ID (e.g., "appearance.animations")
        #[arg(short = 's', long = "setting", conflicts_with_all = ["category", "search"])]
        setting: Option<String>,
        /// Navigate directly to a specific category (e.g., "appearance", "desktop")
        #[arg(long = "category", conflicts_with_all = ["setting", "search"])]
        category: Option<String>,
        /// Start in search mode to browse all settings
        #[arg(long = "search", conflicts_with_all = ["setting", "category"])]
        search: bool,
        /// Open settings in a GUI terminal window (uses the default terminal)
        #[arg(long = "gui")]
        gui: bool,
    },
    /// Video transcription and editing utilities
    Video {
        #[command(subcommand)]
        command: video::VideoCommands,
    },
    /// Wallpaper management commands
    Wallpaper {
        #[command(subcommand)]
        command: wallpaper::cli::WallpaperCommands,
    },
    /// Debugging and diagnostic utilities
    Debug {
        #[command(subcommand)]
        command: DebugCommands,
    },
    /// Shell completion helpers
    Completions {
        #[command(subcommand)]
        command: completions::CompletionCommands,
    },
    /// Update to the latest version
    SelfUpdate,
    /// Update system, dotfiles, and sync games
    Update,
    /// Run autostart tasks (setup assist, update dots, etc.)
    Autostart,
    /// Welcome app for instantOS first-time setup
    Welcome {
        #[command(subcommand)]
        command: Option<WelcomeCommands>,
        /// Open welcome app in a GUI terminal window (uses the default terminal)
        #[arg(long = "gui")]
        gui: bool,
        /// Force live session mode (shows instantOS installation option)
        #[arg(long = "force-live")]
        force_live: bool,
    },
}

fn initialize_cli(cli: &Cli) {
    let format = match cli.output {
        OutputFormatArg::Text => ui::OutputFormat::Text,
        OutputFormatArg::Json => ui::OutputFormat::Json,
    };
    ui::init(format, !cli.no_color);

    if cli.menu_fallback {
        menu::client::force_fallback_mode();
    }

    if cli.debug {
        eprintln!("Debug mode is on");
        crate::ui::set_debug_mode(true);
    }
    diagnostics::init(cli.debug);
    crate::common::package::hydrate_process_path();
}

fn run_async<F, T>(f: F) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("Failed to initialize async runtime")?
        .block_on(f)
}

fn dispatch_command(cli: &Cli) -> Result<()> {
    match &cli.command {
        Some(Commands::Terminal { args }) => {
            std::process::exit(instantos_terminal::run_cli(args.clone()));
        }
        Some(Commands::Arch {
            skill: true,
            command: Some(_),
        }) => anyhow::bail!("Use ins arch --skill on its own"),
        Some(Commands::Arch { skill: true, .. }) => arch::cli::print_config_guide(),
        Some(Commands::Arch {
            command: Some(command),
            ..
        }) => {
            run_async(async {
                execute_with_error_handling(
                    arch::cli::handle_arch_command(command.clone(), cli.debug).await,
                    "Error handling arch command",
                )
            })?;
        }
        Some(Commands::Arch { .. }) => anyhow::bail!("Specify an arch subcommand or --skill"),
        Some(Commands::Game { command }) => {
            execute_with_error_handling(
                game::handle_game_command(command.clone(), cli.debug),
                "Error handling game command",
            )?;
        }
        Some(Commands::Keyhelp { gui }) => {
            execute_with_error_handling(
                keyhelp::run_keyhelp_command(*gui, cli.debug),
                "Error running keyhelp",
            )?;
        }
        Some(Commands::Resolvething { command }) => {
            execute_with_error_handling(
                resolvething::handle_resolvething_command(command.clone(), cli.debug),
                "Error handling resolvething command",
            )?;
        }
        Some(Commands::Dot { command }) => {
            execute_with_error_handling(
                dot::commands::handle_dot_command(command, cli.config.as_deref(), cli.debug),
                "Error handling dot command",
            )?;
        }
        Some(Commands::Dev { command }) => {
            run_async(async {
                execute_with_error_handling(
                    dev::handle_dev_command(command.clone(), cli.debug).await,
                    "Error handling dev command",
                )
            })?;
        }
        Some(Commands::Display) => display::run()?,
        Some(Commands::Open(args)) => {
            open::run(args)?;
        }
        Some(Commands::Launch(args)) => {
            let exit_code = run_async(launch::handle_launch_command(args.clone()))?;
            std::process::exit(exit_code);
        }
        Some(Commands::Pass {
            list,
            gui,
            instantmenu,
            command,
        }) => {
            use pass::PassInterface;
            let interface = if *gui {
                PassInterface::Gui
            } else if *instantmenu {
                PassInterface::InstantMenu
            } else if *list {
                PassInterface::List
            } else {
                PassInterface::Terminal
            };
            let exit_code = pass::handle_pass_command(interface, cli.debug, command.clone())?;
            std::process::exit(exit_code);
        }
        Some(Commands::Assist {
            instantmenu,
            command,
        }) => {
            execute_with_error_handling(
                assist::dispatch_assist_command(*instantmenu, command.clone()),
                "Error handling assist command",
            )?;
        }
        Some(Commands::Doctor {
            command,
            concurrency,
        }) => {
            run_async(doctor::handle_doctor_command(command.clone(), *concurrency))?;
        }
        Some(Commands::Menu { command }) => {
            let exit_code = run_async(async {
                match command {
                    menu::MenuCommands::All => all_menu::run_all_menu(cli.debug).await,
                    _ => menu::handle_menu_command(command.clone(), cli.debug).await,
                }
            })?;
            std::process::exit(exit_code);
        }
        Some(Commands::Notify { command, gui }) => {
            run_async(async {
                execute_with_error_handling(
                    notify::handle_notify_command(command, *gui, cli.debug).await,
                    "Error handling notify command",
                )
            })?;
        }
        Some(Commands::Clip { command, gui }) => {
            execute_with_error_handling(
                clip::handle_clip_command(command, *gui, cli.debug),
                "Error handling clip command",
            )?;
        }
        Some(Commands::Preview { id, key, mime_type }) => {
            preview::handle_preview_command(*id, key.clone(), mime_type.clone())?;
        }
        Some(Commands::Scratchpad { command }) => {
            let compositor = common::compositor::CompositorType::detect();
            let exit_code = command.clone().run(&compositor, cli.debug)?;
            std::process::exit(exit_code);
        }
        Some(Commands::Setup { command }) => {
            execute_with_error_handling(
                setup::handle_setup_command(command.clone()),
                "Error running setup",
            )?;
        }
        Some(Commands::Settings {
            command,
            setting,
            category,
            search,
            gui,
        }) => {
            let navigation =
                settings::commands::SettingsNavigation::from_args(setting, category, *search);
            run_async(async {
                execute_with_error_handling(
                    settings::commands::handle_settings_command(
                        command,
                        navigation,
                        *gui,
                        cli.debug,
                        cli.internal_privileged_mode,
                    ),
                    "Error running settings",
                )
            })?;
        }
        Some(Commands::Video { command }) => {
            run_async(async {
                execute_with_error_handling(
                    video::handle_video_command(command.clone(), cli.debug).await,
                    "Error handling video command",
                )
            })?;
        }
        Some(Commands::Wallpaper { command }) => {
            run_async(async {
                execute_with_error_handling(
                    wallpaper::commands::handle_wallpaper_command(command.clone(), cli.debug).await,
                    "Error handling wallpaper command",
                )
            })?;
        }
        Some(Commands::Debug { command }) => {
            execute_with_error_handling(
                debug::handle_debug_command(command.clone()),
                "Error handling debug command",
            )?;
        }
        Some(Commands::Completions { command }) => {
            execute_with_error_handling(
                completions::handle_completions_command(command),
                "Error handling completions command",
            )?;
        }
        Some(Commands::SelfUpdate) => {
            run_async(async {
                execute_with_error_handling(
                    self_update::self_update().await,
                    "Error during self-update",
                )
            })?;
        }
        Some(Commands::Update) => {
            run_async(async {
                execute_with_error_handling(
                    update::handle_update_command(cli.debug).await,
                    "Error during update",
                )
            })?;
        }
        Some(Commands::Autostart) => {
            run_async(async {
                execute_with_error_handling(
                    autostart::run(cli.debug).await,
                    "Error running autostart",
                )
            })?;
        }
        Some(Commands::Welcome {
            command,
            gui,
            force_live,
        }) => {
            execute_with_error_handling(
                welcome::handle_welcome_command(command, *gui, *force_live, cli.debug),
                "Error running welcome",
            )?;
        }
        None => {
            Cli::command().print_help()?;
            println!();
        }
    }
    Ok(())
}

#[cfg(test)]
mod launch_cli_tests {
    use super::*;

    #[test]
    fn scratchpad_accepts_argv_without_shell_interpretation() {
        let cli = Cli::try_parse_from([
            "ins",
            "scratchpad",
            "show",
            "--terminal",
            "foot",
            "--",
            "printf",
            "hello world",
            "; touch ignored",
        ])
        .unwrap();
        let Some(Commands::Scratchpad {
            command: ScratchpadCommand::Show(args),
        }) = cli.command
        else {
            panic!("expected scratchpad show");
        };
        assert_eq!(
            args.command,
            ["printf", "hello world", "; touch ignored"].map(std::ffi::OsString::from)
        );
        assert!(args.shell_command.is_none());
        assert!(
            Cli::try_parse_from([
                "ins",
                "scratchpad",
                "show",
                "--shell-command",
                "echo hi",
                "--",
                "printf"
            ])
            .is_err()
        );
    }

    #[test]
    fn launch_terminal_mode_accepts_initial_query_and_excludes_mixed_inventory() {
        let cli = Cli::try_parse_from(["ins", "launch", "--terminal", "--query", "vim"]).unwrap();
        let Some(Commands::Launch(args)) = cli.command else {
            panic!("expected launch");
        };
        assert!(args.terminal);
        assert_eq!(args.query.as_deref(), Some("vim"));
        assert!(Cli::try_parse_from(["ins", "launch", "-q", "vim"]).is_ok());
        assert!(Cli::try_parse_from(["ins", "launch", "--terminal", "--include-path"]).is_err());
    }

    #[test]
    fn launch_accepts_menu_backend() {
        let cli = Cli::try_parse_from(["ins", "launch", "--backend", "instantmenu"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Launch(launch::LaunchArgs {
                list: false,
                include_path: false,
                backend: menu::MenuBackend::Instantmenu,
                ..
            }))
        ));
    }

    #[test]
    fn launch_backend_defaults_to_auto() {
        let cli = Cli::try_parse_from(["ins", "launch"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Launch(launch::LaunchArgs {
                list: false,
                include_path: false,
                backend: menu::MenuBackend::Auto,
                ..
            }))
        ));
    }

    #[test]
    fn launch_can_include_path_executables() {
        let cli = Cli::try_parse_from(["ins", "launch", "--include-path"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Launch(launch::LaunchArgs {
                include_path: true,
                ..
            }))
        ));
    }
}

fn main() -> Result<()> {
    let mut early_args = std::env::args_os().skip(1);
    if early_args.next().as_deref() == Some(std::ffi::OsStr::new("terminal")) {
        std::process::exit(instantos_terminal::run_cli(early_args));
    }
    clap_complete::CompleteEnv::with_factory(cli_command).complete();
    let cli = Cli::parse();
    initialize_cli(&cli);
    dispatch_command(&cli)
}

#[cfg(test)]
mod cli_tests {
    use super::{Cli, Commands, cli_command, dispatch_command};
    use clap::Parser;

    #[test]
    fn clap_definition_is_internally_valid() {
        cli_command().debug_assert();
    }

    #[test]
    fn clone_access_modes_are_mutually_exclusive() {
        for prefix in [
            vec!["ins", "dot", "clone"],
            vec!["ins", "dot", "repo", "clone"],
        ] {
            let error = Cli::try_parse_from(prefix.into_iter().chain([
                "local",
                "--read-only",
                "--force-write",
            ]))
            .unwrap_err();
            assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
        }
    }

    #[test]
    fn pass_interfaces_are_mutually_exclusive() {
        assert!(Cli::try_parse_from(["ins", "pass", "--gui", "--list"]).is_err());
        let cli = Cli::try_parse_from(["ins", "pass", "--instantmenu"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Commands::Pass {
                instantmenu: true,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["ins", "pass", "--instantmenu", "--gui"]).is_err());
        assert!(Cli::try_parse_from(["ins", "pass", "--instantmenu", "--list"]).is_err());
    }

    #[test]
    fn arch_skill_runs_without_a_subcommand() -> anyhow::Result<()> {
        let cli = Cli::try_parse_from(["ins", "arch", "--skill"])?;
        assert!(matches!(
            cli.command,
            Some(Commands::Arch {
                skill: true,
                command: None
            })
        ));
        let combined = Cli::try_parse_from(["ins", "arch", "--skill", "exec"])?;
        assert!(dispatch_command(&combined).is_err());
        Cli::try_parse_from(["ins", "arch", "--no-color", "list"])?;
        Ok(())
    }
}
