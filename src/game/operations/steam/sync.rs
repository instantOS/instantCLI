use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::game::config::{InstallationsConfig, InstantGameConfig};
use crate::game::operations::GAME_MENU_SHORTCUT_NAME;
use crate::game::operations::launch::effective_launch_command;

use super::collections::{
    INS_SHORTCUT_TAG, is_ins_managed_shortcut, sync_ins_collection_best_effort,
};
use super::{
    SteamShortcut, build_game_shortcut, build_menu_shortcut, ensure_steam_closed,
    find_steam_userdata_dirs, matches_game_shortcut_name, read_shortcuts_vdf, shortcuts_vdf_path,
    write_shortcuts_with_backup,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkippedReason {
    MissingSaveSetup,
    MissingLaunchCommand,
}

impl SkippedReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::MissingSaveSetup => "save setup missing",
            Self::MissingLaunchCommand => "launch command missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedGame {
    pub name: String,
    pub reason: SkippedReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleReason {
    NoLongerTracked,
    MissingSaveSetup,
    MissingLaunchCommand,
}

impl StaleReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoLongerTracked => "no longer tracked",
            Self::MissingSaveSetup => "save setup missing",
            Self::MissingLaunchCommand => "launch command missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleShortcut {
    pub app_name: String,
    pub reason: StaleReason,
}

#[derive(Debug, Clone)]
pub struct ProfileSyncPlan {
    userdata_dir: PathBuf,
    vdf_path: PathBuf,
    updated_shortcuts: Vec<SteamShortcut>,
    additions: Vec<SteamShortcut>,
    stale_indices: Vec<usize>,
    pub added_games: Vec<String>,
    pub refreshed_games: Vec<String>,
    pub collisions: Vec<String>,
    pub stale: Vec<StaleShortcut>,
}

impl ProfileSyncPlan {
    fn has_membership_changes(&self, remove_stale: bool) -> bool {
        !self.additions.is_empty()
            || !self.refreshed_games.is_empty()
            || (remove_stale && !self.stale.is_empty())
    }
}

#[derive(Debug, Clone, Default)]
pub struct GameShortcutSyncPlan {
    pub skipped: Vec<SkippedGame>,
    pub profiles: Vec<ProfileSyncPlan>,
}

impl GameShortcutSyncPlan {
    #[cfg(test)]
    pub fn added_count(&self) -> usize {
        self.profiles.iter().map(|p| p.added_games.len()).sum()
    }

    #[cfg(test)]
    pub fn refreshed_count(&self) -> usize {
        self.profiles.iter().map(|p| p.refreshed_games.len()).sum()
    }

    #[cfg(test)]
    pub fn collision_count(&self) -> usize {
        self.profiles.iter().map(|p| p.collisions.len()).sum()
    }

    pub fn stale_count(&self) -> usize {
        self.profiles.iter().map(|p| p.stale.len()).sum()
    }

    pub fn stale_shortcuts(&self) -> Vec<&StaleShortcut> {
        self.profiles
            .iter()
            .flat_map(|profile| profile.stale.iter())
            .collect()
    }

    /// Whether applying this plan would change Steam's shortcut files.
    pub fn needs_steam_mutation(&self) -> bool {
        self.profiles.iter().any(|profile| {
            !profile.additions.is_empty()
                || !profile.refreshed_games.is_empty()
                || !profile.stale.is_empty()
        })
    }

    /// Describe the result of applying this plan without writing anything.
    pub fn summarize(&self, remove_stale: bool) -> GameShortcutSyncResult {
        let mut result = GameShortcutSyncResult {
            skipped: self.skipped.clone(),
            ..Default::default()
        };
        for profile in &self.profiles {
            result.added.extend(profile.added_games.iter().cloned());
            result
                .refreshed
                .extend(profile.refreshed_games.iter().cloned());
            result.collisions.extend(profile.collisions.iter().cloned());
            if remove_stale {
                result.removed.extend(profile.stale.iter().cloned());
            } else {
                result.kept.extend(profile.stale.iter().cloned());
            }
        }
        result
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameShortcutSyncResult {
    pub profiles_updated: usize,
    pub added: Vec<String>,
    pub refreshed: Vec<String>,
    pub removed: Vec<StaleShortcut>,
    pub kept: Vec<StaleShortcut>,
    pub collisions: Vec<String>,
    pub skipped: Vec<SkippedGame>,
}

impl GameShortcutSyncResult {
    pub fn has_changes(&self) -> bool {
        !self.added.is_empty()
            || !self.refreshed.is_empty()
            || !self.removed.is_empty()
            || !self.kept.is_empty()
            || !self.collisions.is_empty()
            || !self.skipped.is_empty()
    }
}

enum TrackedEligibility {
    Eligible,
    Skipped(SkippedReason),
}

pub(super) fn plan_game_shortcut_sync_for_userdata(
    config: &InstantGameConfig,
    installations: &InstallationsConfig,
    userdata_dirs: &[PathBuf],
) -> Result<GameShortcutSyncPlan> {
    let mut eligible = Vec::new();
    let mut tracked = HashMap::new();
    let mut skipped = Vec::new();

    for game in &config.games {
        let name = game.name.0.clone();
        let save_ready = config
            .resolve_owner(installations, &config.owner_id(&name))
            .is_ok();
        let eligibility = if !save_ready {
            TrackedEligibility::Skipped(SkippedReason::MissingSaveSetup)
        } else if effective_launch_command(&config.games, &installations.installations, &name)
            .is_none()
        {
            TrackedEligibility::Skipped(SkippedReason::MissingLaunchCommand)
        } else {
            TrackedEligibility::Eligible
        };
        if let TrackedEligibility::Skipped(reason) = &eligibility {
            skipped.push(SkippedGame {
                name: name.clone(),
                reason: *reason,
            });
        } else {
            eligible.push(name.clone());
        }
        tracked.insert(name, eligibility);
    }

    let mut profiles = Vec::new();
    for userdata_dir in userdata_dirs {
        let vdf_path = shortcuts_vdf_path(userdata_dir);
        let shortcuts = read_shortcuts_vdf(&vdf_path).unwrap_or_default();
        let mut updated_shortcuts = shortcuts.clone();
        let mut additions = Vec::new();
        let mut added_games = Vec::new();
        let mut refreshed_games = Vec::new();
        let mut collisions = Vec::new();

        for game_name in &eligible {
            let matching_index = updated_shortcuts.iter().position(|shortcut| {
                is_ins_managed_shortcut(shortcut)
                    && matches_game_shortcut_name(&shortcut.app_name, game_name)
            });
            if let Some(index) = matching_index {
                let desired = build_game_shortcut(game_name);
                let current = &mut updated_shortcuts[index];
                let needs_refresh = current.exe != desired.exe
                    || current.start_dir != desired.start_dir
                    || current.launch_options != desired.launch_options
                    || !current.tags.iter().any(|tag| tag == INS_SHORTCUT_TAG);
                if needs_refresh {
                    current.exe = desired.exe;
                    current.start_dir = desired.start_dir;
                    current.launch_options = desired.launch_options;
                    if !current.tags.iter().any(|tag| tag == INS_SHORTCUT_TAG) {
                        current.tags.push(INS_SHORTCUT_TAG.to_string());
                    }
                    refreshed_games.push(game_name.clone());
                }
            } else if updated_shortcuts
                .iter()
                .any(|shortcut| matches_game_shortcut_name(&shortcut.app_name, game_name))
            {
                collisions.push(game_name.clone());
            } else {
                additions.push(build_game_shortcut(game_name));
                added_games.push(game_name.clone());
            }
        }

        if let Some(current) = updated_shortcuts
            .iter_mut()
            .find(|shortcut| shortcut.app_name == GAME_MENU_SHORTCUT_NAME)
        {
            let desired = build_menu_shortcut();
            let needs_refresh = current.exe != desired.exe
                || current.start_dir != desired.start_dir
                || current.launch_options != desired.launch_options
                || !current.tags.iter().any(|tag| tag == INS_SHORTCUT_TAG);
            if needs_refresh {
                current.exe = desired.exe;
                current.start_dir = desired.start_dir;
                current.launch_options = desired.launch_options;
                if !current.tags.iter().any(|tag| tag == INS_SHORTCUT_TAG) {
                    current.tags.push(INS_SHORTCUT_TAG.to_string());
                }
                refreshed_games.push(GAME_MENU_SHORTCUT_NAME.to_string());
            }
        }

        let mut stale_indices = Vec::new();
        let mut stale = Vec::new();
        for (index, shortcut) in shortcuts.iter().enumerate() {
            if shortcut.app_name == GAME_MENU_SHORTCUT_NAME
                || !is_ins_managed_shortcut(shortcut)
                || eligible
                    .iter()
                    .any(|name| matches_game_shortcut_name(&shortcut.app_name, name))
            {
                continue;
            }
            let reason = tracked
                .iter()
                .find(|(name, _)| matches_game_shortcut_name(&shortcut.app_name, name))
                .map(|(_, eligibility)| match eligibility {
                    TrackedEligibility::Skipped(SkippedReason::MissingSaveSetup) => {
                        StaleReason::MissingSaveSetup
                    }
                    TrackedEligibility::Skipped(SkippedReason::MissingLaunchCommand) => {
                        StaleReason::MissingLaunchCommand
                    }
                    TrackedEligibility::Eligible => StaleReason::NoLongerTracked,
                })
                .unwrap_or(StaleReason::NoLongerTracked);
            stale_indices.push(index);
            stale.push(StaleShortcut {
                app_name: shortcut.app_name.clone(),
                reason,
            });
        }

        profiles.push(ProfileSyncPlan {
            userdata_dir: userdata_dir.clone(),
            vdf_path,
            updated_shortcuts,
            additions,
            stale_indices,
            added_games,
            refreshed_games,
            collisions,
            stale,
        });
    }

    Ok(GameShortcutSyncPlan { skipped, profiles })
}

fn plan_game_shortcut_sync_unchecked() -> Result<GameShortcutSyncPlan> {
    let config = InstantGameConfig::load().context("Failed to load game configuration")?;
    let installations =
        InstallationsConfig::load().context("Failed to load installations configuration")?;
    let userdata_dirs = find_steam_userdata_dirs()?;
    if userdata_dirs.is_empty() {
        bail!(
            "No Steam userdata directories found.\n\
             Is Steam installed?"
        );
    }
    plan_game_shortcut_sync_for_userdata(&config, &installations, &userdata_dirs)
}

/// Build a plan for syncing all configured game shortcuts to Steam.
pub fn plan_game_shortcut_sync() -> Result<GameShortcutSyncPlan> {
    ensure_steam_closed()?;
    plan_game_shortcut_sync_unchecked()
}

/// Read configured games and Steam's shortcut files without requiring Steam to
/// be closed. Use this to decide whether a sync would need to restart Steam.
pub fn inspect_game_shortcut_sync() -> Result<GameShortcutSyncPlan> {
    plan_game_shortcut_sync_unchecked()
}

fn apply_game_shortcut_sync_unchecked(
    plan: &GameShortcutSyncPlan,
    remove_stale: bool,
) -> Result<GameShortcutSyncResult> {
    let mut result = plan.summarize(remove_stale);

    for profile in &plan.profiles {
        if !profile.has_membership_changes(remove_stale) {
            continue;
        }

        let mut final_shortcuts = Vec::new();
        for (index, shortcut) in profile.updated_shortcuts.iter().enumerate() {
            if remove_stale && profile.stale_indices.contains(&index) {
                continue;
            }
            final_shortcuts.push(shortcut.clone());
        }
        final_shortcuts.extend(profile.additions.iter().cloned());

        write_shortcuts_with_backup(&profile.vdf_path, &final_shortcuts)
            .with_context(|| format!("Failed to write {}", profile.vdf_path.display()))?;
        sync_ins_collection_best_effort(&profile.userdata_dir, &final_shortcuts);
        result.profiles_updated += 1;
    }

    Ok(result)
}

/// Apply a previously built sync plan to Steam's shortcut files and collection.
pub fn apply_game_shortcut_sync(
    plan: &GameShortcutSyncPlan,
    remove_stale: bool,
) -> Result<GameShortcutSyncResult> {
    ensure_steam_closed()?;
    apply_game_shortcut_sync_unchecked(plan, remove_stale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::config::{Game, GameInstallation};
    use std::path::Path;

    fn game(name: &str, command: Option<&str>) -> Game {
        let mut game = Game::new(name);
        game.launch_command = command.map(crate::game::launch_command::LaunchCommand::from_shell);
        game
    }

    fn save_installation(name: &str, root: &Path) -> GameInstallation {
        GameInstallation::with_kind(
            name,
            crate::common::TildePath::new(root.join("saves")),
            crate::game::config::PathContentKind::Directory,
        )
    }

    fn shortcut(name: &str, exe: &str, launch: &str, tags: &[&str]) -> SteamShortcut {
        let mut shortcut = SteamShortcut::new(name, exe, "/bin", launch);
        shortcut.tags = tags.iter().map(|tag| tag.to_string()).collect();
        shortcut
    }

    #[test]
    fn plan_adds_refreshes_and_skips_unmanaged_collisions() {
        let temp = tempfile::tempdir().unwrap();
        let config = InstantGameConfig {
            games: vec![
                game("New Game", Some("true")),
                game("Existing Game", Some("old")),
                game("Unmanaged Game", Some("true")),
                game("No Command", None),
                game("No Save", Some("true")),
            ],
            ..Default::default()
        };
        let installations = InstallationsConfig {
            installations: vec![
                save_installation("New Game", temp.path()),
                save_installation("Existing Game", temp.path()),
                save_installation("Unmanaged Game", temp.path()),
                save_installation("No Command", temp.path()),
            ],
            ..Default::default()
        };
        let userdata = temp.path().join("userdata").join("123");
        std::fs::create_dir_all(userdata.join("config")).unwrap();
        let existing_ins = shortcut(
            "Existing Game (ins)",
            "/old/ins",
            "/old",
            &["ins-game", "custom"],
        );
        let unmanaged = shortcut("Unmanaged Game", "/usr/bin/other", "/usr/bin", &[]);
        let stale_removed = shortcut("Removed Game (ins)", "/bin/ins", "/bin", &["ins-game"]);
        let stale_incomplete = shortcut("No Command (ins)", "/bin/ins", "/bin", &["ins-game"]);
        let menu = shortcut(GAME_MENU_SHORTCUT_NAME, "/bin/ins", "/bin", &["ins-game"]);
        let other = shortcut("Discord", "/usr/bin/discord", "/usr/bin", &[]);
        let shortcuts = vec![
            existing_ins.clone(),
            unmanaged,
            stale_removed.clone(),
            stale_incomplete.clone(),
            menu,
            other,
        ];
        std::fs::write(
            shortcuts_vdf_path(&userdata),
            crate::game::operations::steam::write_shortcuts_vdf(&shortcuts),
        )
        .unwrap();

        let plan = plan_game_shortcut_sync_for_userdata(
            &config,
            &installations,
            std::slice::from_ref(&userdata),
        )
        .unwrap();
        assert_eq!(plan.added_count(), 1);
        assert_eq!(plan.refreshed_count(), 2);
        assert_eq!(plan.collision_count(), 1);
        assert_eq!(plan.stale_count(), 2);
        assert_eq!(
            plan.skipped,
            vec![
                SkippedGame {
                    name: "No Command".into(),
                    reason: SkippedReason::MissingLaunchCommand
                },
                SkippedGame {
                    name: "No Save".into(),
                    reason: SkippedReason::MissingSaveSetup
                },
            ]
        );
        let stale = plan.stale_shortcuts();
        assert!(stale.iter().any(|s| {
            s.app_name == "Removed Game (ins)" && s.reason == StaleReason::NoLongerTracked
        }));
        assert!(stale.iter().any(|s| {
            s.app_name == "No Command (ins)" && s.reason == StaleReason::MissingLaunchCommand
        }));

        let result = apply_game_shortcut_sync_unchecked(&plan, true).unwrap();
        assert_eq!(result.profiles_updated, 1);
        assert_eq!(result.added, vec!["New Game"]);
        assert_eq!(
            result.refreshed,
            vec!["Existing Game", GAME_MENU_SHORTCUT_NAME]
        );
        assert_eq!(
            result.removed,
            vec![
                StaleShortcut {
                    app_name: "Removed Game (ins)".into(),
                    reason: StaleReason::NoLongerTracked
                },
                StaleShortcut {
                    app_name: "No Command (ins)".into(),
                    reason: StaleReason::MissingLaunchCommand
                },
            ]
        );
        assert!(result.kept.is_empty());
        assert_eq!(result.collisions, vec!["Unmanaged Game"]);
        assert_eq!(result.skipped.len(), 2);

        let written = read_shortcuts_vdf(&shortcuts_vdf_path(&userdata)).unwrap();
        assert_eq!(written.len(), 5);
        assert!(written.iter().any(|s| s.app_name == "New Game (ins)"));
        let refreshed = written
            .iter()
            .find(|s| s.app_name == "Existing Game (ins)")
            .unwrap();
        assert_ne!(refreshed.exe, existing_ins.exe);
        assert_eq!(refreshed.launch_options, "game launch \"Existing Game\"");
        assert!(refreshed.tags.contains(&"custom".to_string()));
        assert!(written.iter().any(|s| s.app_name == "Unmanaged Game"));
        let refreshed_menu = written
            .iter()
            .find(|s| s.app_name == GAME_MENU_SHORTCUT_NAME)
            .unwrap();
        assert!(refreshed_menu.launch_options.contains("--from-steam"));
        assert!(refreshed_menu.tags.contains(&"ins-game".to_string()));
        assert!(written.iter().any(|s| s.app_name == "Discord"));
        assert!(!written.iter().any(|s| s.app_name == stale_removed.app_name));
        assert!(
            !written
                .iter()
                .any(|s| s.app_name == stale_incomplete.app_name)
        );

        // Re-planning after the sync is idempotent.
        let plan_again =
            plan_game_shortcut_sync_for_userdata(&config, &installations, &[userdata]).unwrap();
        assert_eq!(plan_again.added_count(), 0);
        assert_eq!(plan_again.refreshed_count(), 0);
        assert_eq!(plan_again.stale_count(), 0);
    }

    #[test]
    fn keeping_stale_shortcuts_preserves_them_while_applying_additions() {
        let temp = tempfile::tempdir().unwrap();
        let config = InstantGameConfig {
            games: vec![game("New Game", Some("true"))],
            ..Default::default()
        };
        let installations = InstallationsConfig {
            installations: vec![save_installation("New Game", temp.path())],
            ..Default::default()
        };
        let userdata = temp.path().join("userdata").join("123");
        std::fs::create_dir_all(userdata.join("config")).unwrap();
        let stale = shortcut("Old Game (ins)", "/bin/ins", "/bin", &["ins-game"]);
        std::fs::write(
            shortcuts_vdf_path(&userdata),
            crate::game::operations::steam::write_shortcuts_vdf(&[stale]),
        )
        .unwrap();

        let plan = plan_game_shortcut_sync_for_userdata(
            &config,
            &installations,
            std::slice::from_ref(&userdata),
        )
        .unwrap();
        let result = apply_game_shortcut_sync_unchecked(&plan, false).unwrap();
        assert_eq!(result.added, vec!["New Game"]);
        assert!(result.removed.is_empty());
        assert_eq!(
            result.kept,
            vec![StaleShortcut {
                app_name: "Old Game (ins)".into(),
                reason: StaleReason::NoLongerTracked
            }]
        );
        let written = read_shortcuts_vdf(&shortcuts_vdf_path(&userdata)).unwrap();
        assert!(written.iter().any(|s| s.app_name == "Old Game (ins)"));
        assert!(written.iter().any(|s| s.app_name == "New Game (ins)"));
    }
}
