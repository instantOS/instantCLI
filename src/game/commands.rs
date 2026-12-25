use anyhow::Result;

use crate::common::deps::{RCLONE, RESTIC};
use crate::common::package::{InstallResult, ensure_all, expose_dependency_commands};

use super::cli::{DependencyCommands, GameCommands, GameDiscoverySourceArg};
use super::deps::{
    AddDependencyOptions, InstallDependencyOptions, UninstallDependencyOptions, add_dependency,
    install_dependency, list_dependencies as list_game_dependencies, uninstall_dependency,
};
use super::games::AddGameOptions;
use super::games::{GameManager, remove_game};
use super::games::{discover, display, selection};
use super::menu;
use super::operations::{exec_game_command, launch_game, sync_game_saves};
use super::platforms::discovery::DiscoverySource;
use super::repository::GameRepositoryManager;
use super::repository::manager::InitOptions;
use super::restic::{
    backup_game_saves, handle_restic_command, prune::prune_snapshots, restore_game_saves,
    snapshots::list_snapshots,
};
use super::setup;
use super::utils::validation::prompt_initialize_if_needed;

#[cfg(debug_assertions)]
use super::cli::DebugCommands;

/// Ensure restic is available, prompting for installation if needed
fn ensure_restic_available() -> Result<()> {
    match ensure_all(&[&RESTIC])?.result {
        InstallResult::Installed | InstallResult::AlreadyInstalled => {
            super::utils::validation::check_restic_availability()
        }
        InstallResult::Declined => Err(anyhow::anyhow!("restic installation cancelled")),
        InstallResult::NotAvailable { hint, .. } => {
            Err(anyhow::anyhow!("restic not available: {}", hint))
        }
        InstallResult::Failed { reason } => {
            Err(anyhow::anyhow!("restic installation failed: {}", reason))
        }
    }
}

pub fn handle_game_command(command: GameCommands, debug: bool) -> Result<()> {
    // Game menus and previews can invoke backup tools without going through
    // ensure_all; expose Mise-managed binaries before any bare-name command.
    expose_dependency_commands(&[&RESTIC, &RCLONE])?;
    match command {
        GameCommands::Group { command } => super::save_groups::handle(command),
        GameCommands::Reconcile {
            game_name,
            local,
            snapshot,
        } => {
            let config = super::config::InstantGameConfig::load()?;
            super::save_groups::reconcile(&config, &config.owner_id(&game_name), local, snapshot)
        }
        GameCommands::Init {
            repo,
            password,
            existing,
        } => {
            ensure_restic_available()?;
            handle_init(debug, repo, password, existing)
        }
        GameCommands::Add {
            name,
            description,
            launch_command,
            save_path,
            create_save_path,
            skip_save_setup,
            no_cache,
            save_group,
        } => {
            if let Some(group) = save_group {
                return super::save_groups::add_member(
                    &group,
                    name.as_deref()
                        .ok_or_else(|| anyhow::anyhow!("--save-group requires --name"))?,
                    description,
                    launch_command,
                );
            }
            handle_add(AddGameOptions {
                discovery_launch_hint: None,
                name,
                description,
                launch_command,
                save_path,
                create_save_path,
                skip_save_setup,
                no_cache,
            })
        }
        GameCommands::Discover {
            path,
            sources,
            menu,
            hide_existing,
            no_cache,
        } => handle_discover(
            menu,
            &map_sources(&sources),
            path.as_deref(),
            !no_cache,
            hide_existing,
        ),
        GameCommands::Sync { game_name, force } => {
            ensure_restic_available()?;
            handle_sync(game_name, force)
        }
        GameCommands::Launch { game_name } => launch_game(game_name),
        GameCommands::Exec { command } => exec_game_command(command),
        GameCommands::List => display::list_games(),
        GameCommands::Info { game_name } => handle_info(game_name),
        GameCommands::Menu {
            game_name,
            gui,
            from_steam,
        } => {
            if gui {
                // Steam shortcuts report their launch through the environment as
                // well as --from-steam. Detect both so older shortcuts and
                // Steam-launched processes keep their session alive correctly.
                let from_steam = from_steam || super::operations::steam::launched_from_steam();
                let mut extra = Vec::new();
                if from_steam {
                    extra.push("--from-steam".to_string());
                }
                if let Some(name) = game_name {
                    extra.push(name);
                }
                if from_steam {
                    return crate::common::terminal::launch_menu_in_terminal_exec(
                        "game",
                        "Game Menu",
                        &extra,
                        debug,
                        super::operations::steam::is_game_mode(),
                    );
                }
                return crate::common::terminal::launch_menu_in_terminal(
                    "game",
                    "Game Menu",
                    &extra,
                    debug,
                );
            }
            menu::game_menu_with_options(game_name, from_steam)
        }
        GameCommands::Remove { game_name, force } => remove_game(game_name, force),
        GameCommands::Backup { game_name } => {
            ensure_restic_available()?;
            backup_game_saves(game_name)
        }
        GameCommands::Prune {
            game_name,
            zero_changes,
        } => {
            ensure_restic_available()?;
            prune_snapshots(game_name, zero_changes)
        }
        GameCommands::Restic { args } => {
            ensure_restic_available()?;
            handle_restic_command(args)
        }
        GameCommands::Restore {
            game_name,
            snapshot_id,
            force,
        } => {
            ensure_restic_available()?;
            restore_game_saves(game_name, snapshot_id, force)
        }
        GameCommands::Snapshots { game_name } => {
            ensure_restic_available()?;
            list_snapshots(game_name)
        }
        GameCommands::Setup => {
            ensure_restic_available()?;
            setup::setup_uninstalled_games()
        }
        GameCommands::Relocate { path, game } => GameManager::relocate_game(game, path),
        GameCommands::ScanWinePrefix { prefix, list } => handle_scan_wine_prefix(prefix, list),
        GameCommands::Deps { command } => handle_dependency_command(command),
        #[cfg(debug_assertions)]
        GameCommands::Debug { debug_command } => handle_debug(debug_command),
    }
}

fn handle_scan_wine_prefix(prefix: Option<String>, list: bool) -> Result<()> {
    use crate::common::TildePath;
    use crate::game::platforms::ludusavi;
    use crate::game::utils::path::is_valid_wine_prefix;
    use crate::menu_utils::{FzfSelectable, FzfWrapper, Header};
    use crate::ui::catppuccin::{colors, format_icon_colored};
    use crate::ui::nerd_font::NerdFont;
    use crate::ui::preview::PreviewBuilder;
    use std::path::PathBuf;

    // Resolve prefix path
    let prefix_path: PathBuf = match prefix {
        Some(p) => {
            let expanded = shellexpand::full(&p)
                .map_err(|e| anyhow::anyhow!("Failed to expand path '{}': {}", p, e))?
                .into_owned();
            PathBuf::from(expanded)
        }
        None => {
            // Prompt for prefix path
            let path_input = crate::menu_utils::PathInputBuilder::new()
                .header(
                    crate::menu_utils::HeaderBuilder::new(
                        NerdFont::Wine,
                        "Choose a Wine prefix to scan",
                    )
                    .build(),
                )
                .manual_prompt(format!(
                    "{} Enter Wine prefix path (e.g., ~/.wine or ~/Games/prefix):",
                    char::from(NerdFont::Wine)
                ))
                .scope(crate::menu_utils::FilePickerScope::Directories)
                .picker_hint(format!(
                    "{} Choose a directory containing a drive_c folder",
                    char::from(NerdFont::Info)
                ))
                .manual_option_label(format!("{} Type prefix path", char::from(NerdFont::Edit)))
                .picker_option_label(format!(
                    "{} Browse for prefix directory",
                    char::from(NerdFont::FolderOpen)
                ))
                .choose()?;

            let tilde = match crate::game::utils::path::path_selection_to_tilde(path_input)? {
                Some(t) => t,
                None => return Ok(()),
            };

            tilde.as_path().to_path_buf()
        }
    };

    // Validate it's a wine prefix
    if !is_valid_wine_prefix(&prefix_path) {
        println!(
            "{} '{}' is not a valid Wine prefix (missing drive_c directory).",
            char::from(NerdFont::Warning),
            prefix_path.display()
        );
        return Ok(());
    }

    // Show status
    let status = ludusavi::manifest::manifest_status();
    println!(
        "{} Scanning: {} ({})",
        char::from(NerdFont::Search),
        TildePath::new(prefix_path.clone()).display_string(),
        status
    );

    // Run scan
    let results = ludusavi::collect_wine_prefix_saves(&prefix_path)?;

    if results.is_empty() {
        println!(
            "{} No Ludusavi-compatible saves found in this prefix.",
            char::from(NerdFont::Info)
        );
        return Ok(());
    }

    // List mode: print results
    if list {
        println!("\n{} Discovered saves:\n", char::from(NerdFont::Check));
        for save in &results {
            let tag_str = if !save.tags.is_empty() {
                format!(" [{}]", save.tags.join(", "))
            } else {
                String::new()
            };
            println!(
                "  {} {}{}",
                char::from(NerdFont::File),
                save.game_name,
                tag_str
            );
            println!("    {}", save.save_path);
        }
        println!("\n{} total saves found.", results.len());
        return Ok(());
    }

    // Interactive mode: fzf menu
    #[derive(Clone)]
    struct ScanResultItem {
        game_name: String,
        save_path: String,
        tags: Vec<String>,
    }

    impl FzfSelectable for ScanResultItem {
        fn fzf_display_text(&self) -> String {
            let icon = if self.tags.iter().any(|t| t == "save") {
                format_icon_colored(NerdFont::File, colors::GREEN)
            } else if self.tags.iter().any(|t| t == "config") {
                format_icon_colored(NerdFont::Gear, colors::YELLOW)
            } else {
                format_icon_colored(NerdFont::File, colors::SUBTEXT0)
            };
            format!("{} {}", icon, self.game_name)
        }

        fn fzf_key(&self) -> String {
            format!("{}|{}", self.game_name, self.save_path)
        }

        fn fzf_preview(&self) -> crate::menu::protocol::FzfPreview {
            let tag_str = if self.tags.is_empty() {
                "none".to_string()
            } else {
                self.tags.join(", ")
            };
            PreviewBuilder::new()
                .header(NerdFont::File, &self.game_name)
                .text(&format!("Save path: {}", self.save_path))
                .text(&format!("Tags: {}", tag_str))
                .blank()
                .subtext("Press Enter to add this game to tracking")
                .build()
        }
    }

    let items: Vec<ScanResultItem> = results
        .into_iter()
        .map(|r| ScanResultItem {
            game_name: r.game_name,
            save_path: r.save_path,
            tags: r.tags,
        })
        .collect();

    let result = FzfWrapper::builder()
        .header(Header::fancy("Discovered Saves"))
        .prompt("Select")
        .responsive_layout()
        .items(items)
        .padded()
        .select_one()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(item) => {
            // Pre-fill add game with discovered details
            handle_add(AddGameOptions {
                discovery_launch_hint: None,
                name: Some(item.game_name),
                description: None,
                launch_command: None,
                save_path: Some(item.save_path),
                create_save_path: false,
                skip_save_setup: false,
                no_cache: false,
            })
        }
        crate::menu_utils::DialogOutcome::Cancelled => Ok(()),
    }
}

fn handle_init(
    debug: bool,
    repo: Option<String>,
    password: Option<String>,
    existing: bool,
) -> Result<()> {
    let interactive = repo.is_none();
    let outcome = GameRepositoryManager::initialize_game_manager(
        debug,
        InitOptions {
            repo,
            password,
            existing,
        },
    )?;
    if interactive && outcome == super::repository::manager::InitOutcome::Ready {
        use crate::game::setup_choice::{Choice, select};
        use crate::menu_utils::HeaderBuilder;
        use crate::ui::catppuccin::colors;
        use crate::ui::nerd_font::NerdFont;

        let choices = vec![
            Choice {
                icon: NerdFont::Check,
                color: colors::GREEN,
                label: "Finish",
                description: "Leave setup with your backup location saved.",
                tip: "You can set up games later from the game menu.",
                value: false,
            },
            Choice {
                icon: NerdFont::Gamepad,
                color: colors::MAUVE,
                label: "Set up games",
                description: "Choose games to configure on this device.",
                tip: "Review detected games and existing backups before choosing save paths.",
                value: true,
            },
        ];
        let header = HeaderBuilder::new(NerdFont::CloudCheck, "Backup storage is ready");
        if select(header, choices)?.is_some_and(|choice| choice.value) {
            setup::setup_uninstalled_games()?
        }
    }
    Ok(())
}

fn handle_add(options: AddGameOptions) -> Result<()> {
    // Prompt to initialize if not already initialized
    if !prompt_initialize_if_needed()? {
        return Ok(());
    }
    GameManager::add_game(options)
}

fn handle_sync(game_name: Option<String>, force: bool) -> Result<()> {
    let report = sync_game_saves(game_name, force, &mut |_| {})?;
    if report.summary.errors > 0 {
        return Err(anyhow::anyhow!(
            "sync completed with {} errors",
            report.summary.errors
        ));
    }
    Ok(())
}

fn handle_discover(
    menu: bool,
    sources: &[DiscoverySource],
    path: Option<&str>,
    use_cache: bool,
    hide_existing: bool,
) -> Result<()> {
    if menu {
        discover::print_streaming_menu_rows(sources, path, use_cache, hide_existing)
    } else {
        discover::list_discovered_games(sources, path, use_cache)
    }
}

fn map_sources(sources: &[GameDiscoverySourceArg]) -> Vec<DiscoverySource> {
    sources
        .iter()
        .copied()
        .map(|source| match source {
            GameDiscoverySourceArg::Switch => DiscoverySource::Switch,
            GameDiscoverySourceArg::Lichii => DiscoverySource::Lichii,
            GameDiscoverySourceArg::Ps2 => DiscoverySource::Ps2,
            GameDiscoverySourceArg::Ps1 => DiscoverySource::Ps1,
            GameDiscoverySourceArg::ThreeDs => DiscoverySource::ThreeDs,
            GameDiscoverySourceArg::Epic => DiscoverySource::Epic,
            GameDiscoverySourceArg::Steam => DiscoverySource::Steam,
            GameDiscoverySourceArg::Faugus => DiscoverySource::Faugus,
            GameDiscoverySourceArg::Wine => DiscoverySource::Wine,
        })
        .collect()
}

fn handle_info(game_name: Option<String>) -> Result<()> {
    let game_name = match game_name {
        Some(name) => name,
        None => match selection::select_game_interactive(None)? {
            Some(name) => name,
            None => return Ok(()),
        },
    };

    display::show_game_details(&game_name)
}

fn handle_dependency_command(command: DependencyCommands) -> Result<()> {
    match command {
        DependencyCommands::Add {
            game_name,
            dependency_id,
            path,
        } => add_dependency(AddDependencyOptions {
            game_name,
            dependency_id,
            source_path: path,
        }),
        DependencyCommands::Install {
            game_name,
            dependency_id,
            path,
        } => install_dependency(InstallDependencyOptions {
            game_name,
            dependency_id,
            install_path: path,
        }),
        DependencyCommands::Uninstall {
            game_name,
            dependency_id,
        } => uninstall_dependency(UninstallDependencyOptions {
            game_name,
            dependency_id,
        }),
        DependencyCommands::List { game_name } => list_game_dependencies(game_name),
    }
}

#[cfg(debug_assertions)]
fn handle_debug(debug_command: DebugCommands) -> Result<()> {
    match debug_command {
        DebugCommands::Tags { game_name } => handle_debug_tags(game_name),
    }
}

#[cfg(debug_assertions)]
fn handle_debug_tags(game_name: Option<String>) -> Result<()> {
    use crate::game::config::InstantGameConfig;
    use crate::game::restic::tags;
    use crate::restic::wrapper::ResticWrapper;
    use anyhow::Context;

    let config = InstantGameConfig::load().context("Failed to load game configuration")?;

    let restic = ResticWrapper::new(
        config.repo.as_path().to_string_lossy().to_string(),
        config.repo_password.clone(),
    )
    .context("Failed to initialize restic wrapper")?;

    let snapshots_json = if let Some(game_name) = game_name {
        // Get snapshots for specific game
        restic
            .list_snapshots_filtered(Some(tags::create_game_tags(&game_name)))
            .context("Failed to list snapshots for game")?
    } else {
        // Get all snapshots with instantgame tag
        restic
            .list_snapshots_filtered(Some(vec![tags::INSTANT_GAME_TAG.to_string()]))
            .context("Failed to list snapshots")?
    };

    let snapshots: Vec<crate::restic::wrapper::Snapshot> =
        serde_json::from_str(&snapshots_json).context("Failed to parse snapshot data")?;

    if snapshots.is_empty() {
        println!("No snapshots found.");
        return Ok(());
    }

    let debug_output = tags::debug_snapshot_tags(&snapshots);
    print!("{debug_output}");

    Ok(())
}
