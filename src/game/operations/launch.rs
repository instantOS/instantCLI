use std::collections::{BTreeSet, HashMap};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};

use crate::common::deps::UMU_LAUNCHER;
use crate::common::package::{InstallResult, ensure_all};
use crate::game::config::{Game, GameInstallation, InstallationsConfig, InstantGameConfig};
use crate::game::launch_command::LaunchCommand;
use crate::game::platforms::deps::dependencies_for_launch_command;
use crate::menu_utils::{FzfSelectable, FzfWrapper};

use super::sync::SyncReport;
use super::ui_dialog::{GameUi, after_launch};

const POST_LAUNCH_SYNC_DELAY: Duration = Duration::from_secs(5);
const PRE_LAUNCH_SYNC_GUIDANCE: &str = "Could not sync saves before launch. Run `ins game init` to review backup storage; for rclone account or login problems, run `rclone config`. The game was not launched";

/// Handle game launching
pub fn launch_game(game_name: Option<String>) -> Result<()> {
    let ui = GameUi::detect();
    let result = launch_with_ui(game_name, &ui);
    if let Err(error) = &result {
        ui.error(&format!("{error:#}"));
    }
    result
}

fn launch_with_ui(game_name: Option<String>, ui: &GameUi) -> Result<()> {
    let game_config = InstantGameConfig::load().context("Failed to load game configuration")?;
    let installations =
        InstallationsConfig::load().context("Failed to load installations configuration")?;

    let launchables = collect_launchable_games(&game_config.games, &installations.installations);

    if launchables.is_empty() {
        println!(
            "No launch commands are configured. Add a launch command in games.toml or installations.toml."
        );
        return Ok(());
    }

    let selected = if let Some(requested) = game_name {
        match launchables.iter().find(|game| game.name == requested) {
            Some(game) => game.clone(),
            None => {
                eprintln!("No launch command configured for '{requested}'.");
                return Err(anyhow!("No launch command configured for '{}'.", requested));
            }
        }
    } else {
        match select_launchable_game(&launchables)? {
            Some(game) => game,
            None => return Ok(()),
        }
    };

    game_config.validate_ownership(&installations)?;
    // Setup can invoke installers and edit storage configuration. Do it before
    // holding save locks, and only for games that actually use backups.
    if installations
        .owner_saves(&game_config.owner_id(&selected.name))
        .is_ok()
        && !ui.prepare_backups(&selected.name, &game_config)?
    {
        return Ok(());
    }
    let owner_id = game_config.owner_id(&selected.name);
    let owner_lock = crate::game::save_runtime::SaveLock::owner(&owner_id)?;
    // Recheck after locking so a newly configured save binding cannot be
    // bypassed by a launch that started while setup was still running.
    let game_config = InstantGameConfig::load()?;
    let installations = InstallationsConfig::load()?;
    anyhow::ensure!(
        game_config.owner_id(&selected.name) == owner_id,
        "Save ownership changed; retry launching the game"
    );
    game_config.validate_ownership(&installations)?;
    if installations.owner_saves(&owner_id).is_err() {
        anyhow::ensure!(
            matches!(owner_id, crate::game::ownership::OwnerId::Game(_))
                && game_config
                    .games
                    .iter()
                    .any(|game| game.name.0 == selected.name),
            "Bind the shared save group before launching this game"
        );
        return launch_without_backups(&selected, ui, owner_lock);
    }
    let title = format!("InstantCLI - {}", selected.name);
    let report = ui
        .sync_owner(&title, Duration::ZERO, &selected.name, &owner_id)
        .context(PRE_LAUNCH_SYNC_GUIDANCE)?;
    ensure_game_synced(&report, &selected.name, "Pre-launch").context(PRE_LAUNCH_SYNC_GUIDANCE)?;
    ui.notify_conflicts(&report);
    after_launch(run_launch_command(&selected), || {
        let report = ui.sync_owner(&title, POST_LAUNCH_SYNC_DELAY, &selected.name, &owner_id)?;
        ensure_game_synced(&report, &selected.name, "Post-exit")?;
        ui.completed(&report);
        Ok(())
    })?;

    println!("Finished launch workflow for {}", selected.name);

    Ok(())
}

fn launch_without_backups(
    game: &LaunchableGame,
    ui: &GameUi,
    owner_lock: crate::game::save_runtime::SaveLock,
) -> Result<()> {
    let message = crate::game::games::prompts::save_setup_message(&game.name);
    crate::ui::emit(
        crate::ui::Level::Info,
        "game.launch.backups_not_configured",
        &message,
        Some(serde_json::json!({"game": game.name, "backups_configured": false})),
    );
    ui.remind_save_setup(&game.name);
    if !ui.confirm(&message, "Launch without backups", "Cancel")? {
        return Ok(());
    }

    let launch = run_launch_command(game);
    drop(owner_lock);
    after_launch(launch, || {
        ui.remind_save_setup(&game.name);
        println!("{message}");
        if ui.confirm(
            &format!("Set up save backups for '{}' now?\n\nIf the game has created its save files, select their location now. You can also choose Later and set up saves from the game's menu.", game.name),
            "Set up saves", "Later",
        )? {
            ui.configure_saves(&game.name)?;
        }
        Ok(())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LaunchableGame {
    name: String,
    effective_command: LaunchCommand,
    game_command: Option<LaunchCommand>,
    installation_command: Option<LaunchCommand>,
    source: LaunchCommandSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaunchCommandSource {
    Installation,
    GameConfig,
}

impl LaunchCommandSource {
    fn label(self) -> &'static str {
        match self {
            LaunchCommandSource::Installation => "installations.toml",
            LaunchCommandSource::GameConfig => "games.toml",
        }
    }
}

impl FzfSelectable for LaunchableGame {
    fn fzf_display_text(&self) -> String {
        format!("{} ({})", self.name, self.source.label())
    }

    fn fzf_preview(&self) -> crate::menu::protocol::FzfPreview {
        use crate::menu::protocol::FzfPreview;

        let mut preview = format!(
            "Game: {}\nEffective source: {}\n",
            self.name,
            self.source.label()
        );

        if let Some(cmd) = &self.installation_command {
            preview.push_str(&format!("installations.toml: {cmd}\n"));
        }

        if let Some(cmd) = &self.game_command {
            preview.push_str(&format!("games.toml: {cmd}\n"));
        }

        preview.push_str(&format!("Effective command: {}", self.effective_command));

        FzfPreview::Text(preview)
    }

    fn fzf_key(&self) -> String {
        self.name.clone()
    }
}

pub(crate) fn effective_launch_command(
    games: &[Game],
    installations: &[GameInstallation],
    game_name: &str,
) -> Option<LaunchCommand> {
    let installation_command = installations
        .iter()
        .find(|installation| installation.game_name.0 == game_name)
        .and_then(|installation| installation.launch_command.clone());
    let game_command = games
        .iter()
        .find(|game| game.name.0 == game_name)
        .and_then(|game| game.launch_command.clone());
    installation_command.or(game_command)
}

fn collect_launchable_games(
    games: &[Game],
    installations: &[GameInstallation],
) -> Vec<LaunchableGame> {
    let mut games_by_name: HashMap<String, &Game> = HashMap::new();
    for game in games {
        games_by_name.insert(game.name.0.clone(), game);
    }

    let mut installations_by_name: HashMap<String, &GameInstallation> = HashMap::new();
    for installation in installations {
        installations_by_name.insert(installation.game_name.0.clone(), installation);
    }

    let mut names: BTreeSet<String> = BTreeSet::new();
    names.extend(games_by_name.keys().cloned());
    names.extend(installations_by_name.keys().cloned());

    let mut launchables = Vec::new();

    for name in names {
        let installation_command = installations_by_name
            .get(&name)
            .and_then(|installation| installation.launch_command.clone());
        let game_command = games_by_name
            .get(&name)
            .and_then(|game| game.launch_command.clone());

        let (effective_command, source) = if let Some(cmd) = installation_command.as_ref() {
            (cmd.clone(), LaunchCommandSource::Installation)
        } else if let Some(cmd) = game_command.as_ref() {
            (cmd.clone(), LaunchCommandSource::GameConfig)
        } else {
            continue;
        };

        launchables.push(LaunchableGame {
            name,
            effective_command,
            game_command,
            installation_command,
            source,
        });
    }

    launchables
}

fn select_launchable_game(launchables: &[LaunchableGame]) -> Result<Option<LaunchableGame>> {
    if launchables.is_empty() {
        return Ok(None);
    }

    if launchables.len() == 1 {
        return Ok(Some(launchables[0].clone()));
    }

    let result = FzfWrapper::builder()
        .gamepad_navigation(true)
        .prompt("Launch game")
        .header("Select a game to launch")
        .items(launchables.to_vec())
        .select_one()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(game) => Ok(Some(game)),
        crate::menu_utils::DialogOutcome::Cancelled => Ok(None),
    }
}

fn ensure_game_synced(report: &SyncReport, game_name: &str, phase: &str) -> Result<()> {
    match report.failure_for(game_name) {
        Some(error) => Err(anyhow!(
            "{} save sync failed for '{}': {}",
            phase,
            game_name,
            error
        )),
        None => Ok(()),
    }
}

fn run_launch_command(game: &LaunchableGame) -> Result<()> {
    println!("Running launch command for {}", game.name);

    let outcome = ensure_all(dependencies_for_launch_command(&game.effective_command))?;
    let resolved_umu = outcome
        .command(&UMU_LAUNCHER)
        .map(|command| command.program().to_path_buf());
    match outcome.result {
        InstallResult::Installed | InstallResult::AlreadyInstalled => {}
        InstallResult::Declined => return Err(anyhow!("umu-launcher installation cancelled")),
        InstallResult::NotAvailable { hint, .. } => {
            return Err(anyhow!("umu-launcher is not available: {}", hint));
        }
        InstallResult::Failed { reason } => {
            return Err(anyhow!("umu-launcher installation failed: {}", reason));
        }
    }

    // Every check has passed and the game is about to start: remember the
    // launch so the game menu can rank this game first.
    crate::game::frecency::record_launch(&game.name);

    let mut command = Command::new("sh");
    command.arg("-c").arg(game.effective_command.as_str());
    if let Some(program) = resolved_umu
        && let Some(directory) = program.parent()
    {
        // Steam launches INS with a minimal PATH. The launch command stores
        // `umu-run` by name, so expose the directory of the command resolved
        // during ensure (for example a mise-managed install) to the shell.
        let mut paths = vec![directory.to_path_buf()];
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        command.env(
            "PATH",
            std::env::join_paths(paths).context("Failed to build launch PATH")?,
        );
    }

    let status = command.status().with_context(|| {
        format!(
            "Failed to execute launch command '{}'.",
            game.effective_command
        )
    })?;

    if !status.success() {
        eprintln!(
            "Launch command exited with status {:?} for '{}'",
            status.code(),
            game.name
        );
        return Err(anyhow!(
            "Launch command exited with status {:?} for '{}'.",
            status.code(),
            game.name
        ));
    }

    println!("Launch command completed for {}", game.name);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::game::config::GameInstallation;
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};
    use std::path::PathBuf;

    /// Launches update the game menu's history; keep that cache in the
    /// test's temp dir.
    fn isolated_cache(temp: &tempfile::TempDir) -> crate::dot::test_util::EnvGuard {
        crate::dot::test_util::EnvGuard::set("XDG_CACHE_HOME", temp.path())
    }

    #[test]
    #[serial_test::serial]
    fn launch_executes_raw_shell_command_without_dropping_env_or_arguments() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir()?;
        let _cache = isolated_cache(&temp);
        let game_dir = temp.path().join("Game");
        let bin_dir = temp.path().join("bin");
        let cwd_record = temp.path().join("cwd");
        let env_record = temp.path().join("env");
        let args_record = temp.path().join("args");
        std::fs::create_dir_all(&game_dir)?;
        std::fs::create_dir_all(&bin_dir)?;
        let executable = game_dir.join("Game64.exe");
        std::fs::write(&executable, b"")?;

        let wine = bin_dir.join("wine");
        std::fs::write(
            &wine,
            format!(
                "#!/bin/sh\npwd -P > {}\nprintf '%s\\n' \"${{DXVK_HUD:-}}\" > {}\nprintf '%s\\n' \"$@\" > {}\n",
                crate::common::shell::shell_quote(&cwd_record.to_string_lossy()),
                crate::common::shell::shell_quote(&env_record.to_string_lossy()),
                crate::common::shell::shell_quote(&args_record.to_string_lossy()),
            ),
        )?;
        std::fs::set_permissions(&wine, std::fs::Permissions::from_mode(0o755))?;

        let mut paths = vec![bin_dir];
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        let _path = crate::dot::test_util::EnvGuard::set("PATH", std::env::join_paths(paths)?);

        let command = format!(
            "cd -- {} && DXVK_HUD=1 wine {} --custom-flag",
            crate::common::shell::shell_quote(&game_dir.to_string_lossy()),
            crate::common::shell::shell_quote(&executable.to_string_lossy())
        );
        let selected =
            collect_launchable_games(&[game("Wine Game", Some(&command))], &[]).remove(0);
        run_launch_command(&selected)?;

        let recorded_cwd = std::fs::read_to_string(&cwd_record)?;
        assert_eq!(
            std::fs::canonicalize(recorded_cwd.trim())?,
            std::fs::canonicalize(&game_dir)?
        );
        assert_eq!(std::fs::read_to_string(&env_record)?.trim(), "1");
        assert_eq!(
            std::fs::read_to_string(&args_record)?,
            format!("{}\n--custom-flag\n", executable.display())
        );
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn recognized_wine_command_keeps_custom_env_when_executed() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir()?;
        let _cache = isolated_cache(&temp);
        let game_dir = temp.path().join("Game");
        let bin_dir = temp.path().join("bin");
        let env_record = temp.path().join("env");
        std::fs::create_dir_all(&game_dir)?;
        std::fs::create_dir_all(&bin_dir)?;
        let executable = game_dir.join("Game64.exe");
        std::fs::write(&executable, b"")?;

        let wine = bin_dir.join("wine");
        std::fs::write(
            &wine,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"${{DXVK_HUD:-}}\" > {}\n",
                crate::common::shell::shell_quote(&env_record.to_string_lossy()),
            ),
        )?;
        std::fs::set_permissions(&wine, std::fs::Permissions::from_mode(0o755))?;

        let mut paths = vec![bin_dir];
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        let _path = crate::dot::test_util::EnvGuard::set("PATH", std::env::join_paths(paths)?);

        let command = format!(
            "DXVK_HUD=1 WINEPREFIX=/tmp/prefix wine {}",
            crate::common::shell::shell_quote(&executable.to_string_lossy())
        );
        let selected =
            collect_launchable_games(&[game("Wine Game", Some(&command))], &[]).remove(0);
        assert!(matches!(
            selected.effective_command.parsed().kind,
            crate::game::launch_command::LaunchCommandKind::Wine(_)
        ));
        run_launch_command(&selected)?;

        assert_eq!(std::fs::read_to_string(&env_record)?.trim(), "1");
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn unbacked_launch_requires_consent_and_releases_its_lock_on_cancel() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let _cache = isolated_cache(&temp);
        let marker = temp.path().join("ran");
        let command = format!(
            "touch {}",
            crate::common::shell::shell_quote(&marker.to_string_lossy())
        );
        let selected = collect_launchable_games(&[game("New game", Some(&command))], &[]).remove(0);
        let path = temp.path().join("owner.lock");
        let lock = crate::game::save_runtime::SaveLock::at(&path)?;
        let _guard = MockQueue::new().confirm_no().guard();
        launch_without_backups(&selected, &GameUi::terminal(), lock)?;
        assert!(!marker.exists());
        // Declining means the game was never played.
        assert_eq!(
            crate::game::frecency::LaunchHistory::load().score("New game"),
            0.0
        );
        let _lock = crate::game::save_runtime::SaveLock::at(&path)?;
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn unbacked_launch_runs_then_offers_setup_without_claiming_a_backup() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let _cache = isolated_cache(&temp);
        let marker = temp.path().join("ran");
        let command = format!(
            "touch {}",
            crate::common::shell::shell_quote(&marker.to_string_lossy())
        );
        let selected = collect_launchable_games(&[game("New game", Some(&command))], &[]).remove(0);
        let path = temp.path().join("owner.lock");
        let lock = crate::game::save_runtime::SaveLock::at(&path)?;
        let _guard = MockQueue::new().confirm_yes().confirm_no().guard();
        launch_without_backups(&selected, &GameUi::terminal(), lock)?;
        assert!(marker.exists());
        // A launch that ran is remembered for the game menu.
        assert!(crate::game::frecency::LaunchHistory::load().score("New game") > 0.0);
        let _lock = crate::game::save_runtime::SaveLock::at(&path)?;
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    fn game(name: &str, launch_command: Option<&str>) -> Game {
        let mut g = Game::new(name);
        g.launch_command = launch_command.map(LaunchCommand::from_shell);
        g
    }

    fn installation(name: &str, launch_command: Option<&str>) -> GameInstallation {
        let mut inst = GameInstallation::with_kind(
            name,
            TildePath::new(PathBuf::from("/tmp/instantcli-tests")),
            crate::game::config::PathContentKind::Directory,
        );
        inst.launch_command = launch_command.map(LaunchCommand::from_shell);
        inst
    }

    #[test]
    fn installation_overrides_game_command() {
        let games = vec![game("Example", Some("game_cmd"))];
        let installations = vec![installation("Example", Some("install_cmd"))];

        let launchables = collect_launchable_games(&games, &installations);

        assert_eq!(launchables.len(), 1);
        let launchable = &launchables[0];
        assert_eq!(
            launchable.effective_command,
            LaunchCommand::from_shell("install_cmd")
        );
        assert_eq!(launchable.source, LaunchCommandSource::Installation);
        assert_eq!(
            launchable.installation_command,
            Some(LaunchCommand::from_shell("install_cmd"))
        );
        assert_eq!(
            launchable.game_command,
            Some(LaunchCommand::from_shell("game_cmd"))
        );
    }

    #[test]
    fn game_command_used_when_installation_missing() {
        let games = vec![game("Example", Some("game_cmd"))];
        let installations: Vec<GameInstallation> = vec![];

        let launchables = collect_launchable_games(&games, &installations);

        assert_eq!(launchables.len(), 1);
        let launchable = &launchables[0];
        assert_eq!(
            launchable.effective_command,
            LaunchCommand::from_shell("game_cmd")
        );
        assert_eq!(launchable.source, LaunchCommandSource::GameConfig);
        assert_eq!(launchable.installation_command, None);
        assert_eq!(
            launchable.game_command,
            Some(LaunchCommand::from_shell("game_cmd"))
        );
    }

    #[test]
    fn games_without_command_are_filtered_out() {
        let games = vec![game("NoCommand", None)];
        let installations = vec![installation("Other", None)];

        let launchables = collect_launchable_games(&games, &installations);

        assert!(launchables.is_empty());
    }
}
