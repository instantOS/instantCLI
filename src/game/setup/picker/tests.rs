use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use anyhow::Result;

use crate::game::config::{DiscoveryLink, Game, InstallationsConfig, InstantGameConfig};
use crate::game::games::discover::DiscoveredGameRecord;
use crate::game::launch_command::EmulatorPlatform;
use crate::game::platforms::discovery::{DiscoveryLaunchHint, EmulatorSaveSource};
use crate::game::setup::catalog::{Histories, RepositoryLookup, discovery_key};
use crate::game::setup::restic::SnapshotOverview;
use crate::menu_utils::{
    ChoiceFrame, FzfSelectable, MenuCursor, MockQueue, scripted_responses_remaining,
};
use crate::ui::nerd_font::NerdFont;

use super::model::{
    Action, FrameInput, LocalScan, Row, frame, linked_name, matches, trusted_match,
};
use super::sort::SetupSort;
use super::view::{
    BrowseOptions, HistoryChoice, LocalChoice, browse, choose_history, choose_local,
};

fn witcher() -> DiscoveredGameRecord {
    DiscoveredGameRecord {
        name: "Witcher 3".into(),
        platform: "Steam".into(),
        platform_short: "Steam".into(),
        unique_key: "steam:292030".into(),
        title_id: None,
        possible_save_title: None,
        launch_hint: Some(DiscoveryLaunchHint::Steam { app_id: 292030 }),
        save_path: None,
        game_path: None,
        prefix_path: None,
        existing: false,
        tracked_name: None,
    }
}

#[test]
fn earlier_azahar_links_require_confirmation_again() {
    let local = DiscoveredGameRecord {
        name: "Phoenix Wright".into(),
        platform: "Nintendo 3DS".into(),
        platform_short: "3DS".into(),
        unique_key: "azahar:Native:00040000000F1400|/saves/phoenix".into(),
        title_id: Some("00040000000F1400".into()),
        launch_hint: Some(DiscoveryLaunchHint::Emulator {
            platform: EmulatorPlatform::Azahar,
            source: EmulatorSaveSource::Native,
            game: Some("/roms/phoenix.3ds".into()),
        }),
        ..witcher()
    };
    let mut links = vec![DiscoveryLink {
        repository: "repo".into(),
        discovery_key: format!("local:{}", local.unique_key),
        game_name: "Fire Emblem".into(),
    }];
    assert_eq!(linked_name(&local, &links, "repo"), None);
    links.push(DiscoveryLink {
        repository: "repo".into(),
        discovery_key: discovery_key(&local),
        game_name: "Phoenix Wright".into(),
    });
    assert_eq!(linked_name(&local, &links, "repo"), Some("Phoenix Wright"));
}

#[test]
fn local_chooser_skips_completed_empty_discovery() -> Result<()> {
    let _menu = MockQueue::new().cancel_selection().guard();
    assert!(matches!(
        choose_local(
            "Easy Delivery Co",
            &SnapshotOverview::default(),
            &LocalScan::idle(),
            &InstallationsConfig::default(),
            "repo",
        )?,
        LocalChoice::Manual
    ));
    assert_eq!(scripted_responses_remaining(), 1);
    Ok(())
}

#[test]
fn local_chooser_can_find_a_game_under_another_name() -> Result<()> {
    let local = LocalScan::with_records(vec![witcher()]);
    let history = SnapshotOverview::default();
    let installations = InstallationsConfig::default();
    let _menu = MockQueue::new()
        .select_index(1)
        .cancel_selection()
        .select_index(1)
        .select_index(0)
        .guard();

    let choice = choose_local("Different Title", &history, &local, &installations, "repo")?;
    assert!(matches!(choice, LocalChoice::Use(record) if record.unique_key == "steam:292030"));
    assert_eq!(scripted_responses_remaining(), 0);
    Ok(())
}

#[test]
fn setup_frame_groups_games_and_labels_actions() -> Result<()> {
    let config = InstantGameConfig::default();
    let installations = InstallationsConfig::default();
    let local = LocalScan::idle();
    let histories = Histories::new();
    let repo_result = Ok(histories);
    let frame = frame(FrameInput {
        config: &config,
        installations: &installations,
        local: &local,
        repo_result: Some(&repo_result),
        cached: None,
        repo_key: "repo",
        scanning_directory: false,
        hide_existing: false,
        sort: SetupSort::default(),
        discovery_finished: true,
    });
    let rows: Vec<_> = frame.rows.iter().map(|row| row.item()).collect();
    let row = |id: &str| {
        rows.iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("missing row {id}"))
    };

    assert_eq!(row("section:games").action, Action::Heading);
    assert!(!row("section:games").fzf_is_selectable());
    assert!(row("scan").label.contains(char::from(NerdFont::FolderOpen)));
    assert!(row("manual").label.contains(char::from(NerdFont::Edit)));
    assert!(row("back").label.contains(char::from(NerdFont::ArrowLeft)));
    let status = frame.status.as_deref().expect("missing status line");
    assert!(status.contains(char::from(NerdFont::CheckCircle)));
    assert!(status.contains("Repository checked"));
    Ok(())
}

#[test]
fn local_rows_put_platform_and_backup_icons_after_the_name() -> Result<()> {
    let local = LocalScan::with_records(vec![witcher()]);
    let histories = Histories::from([(
        "The Witcher 3: Wild Hunt".into(),
        SnapshotOverview {
            steam_ids: BTreeSet::from([292030]),
            ..Default::default()
        },
    )]);
    let repo_result = Ok(histories);
    let config = InstantGameConfig::default();
    let installations = InstallationsConfig::default();
    let frame = frame(FrameInput {
        config: &config,
        installations: &installations,
        local: &local,
        repo_result: Some(&repo_result),
        cached: None,
        repo_key: "repo",
        scanning_directory: false,
        hide_existing: false,
        sort: SetupSort::default(),
        discovery_finished: true,
    });
    let row = frame
        .rows
        .iter()
        .map(|row| row.item())
        .find(|row| matches!(row.action, Action::Local(ref key) if key == "steam:292030"))
        .expect("missing discovered game row");
    let label = crate::ui::text::strip_ansi(&row.label);
    assert!(label.contains(char::from(NerdFont::Steam)), "{label:?}");
    assert!(
        label.contains(char::from(NerdFont::BackupRestore)),
        "{label:?}"
    );
    assert!(label.contains("Witcher 3"), "{label:?}");
    assert!(!label.contains('—'), "{label:?}");
    Ok(())
}

#[test]
fn hide_tracked_keeps_the_pending_setup_entry() {
    let mut tracked = witcher();
    tracked.existing = true;
    tracked.tracked_name = Some(tracked.name.clone());
    let config = InstantGameConfig {
        games: vec![Game::new(tracked.name.as_str())],
        ..Default::default()
    };
    let local_action = Action::Local(tracked.unique_key.clone());
    let setup_action = Action::Existing(tracked.name.clone());
    let local = LocalScan::with_records(vec![tracked]);
    let installations = InstallationsConfig::default();
    let repo_result = Ok(Histories::new());

    for (hide_existing, expected, absent) in [
        (false, &local_action, &setup_action),
        (true, &setup_action, &local_action),
    ] {
        let frame = frame(FrameInput {
            config: &config,
            installations: &installations,
            local: &local,
            repo_result: Some(&repo_result),
            cached: None,
            repo_key: "repo",
            scanning_directory: false,
            hide_existing,
            sort: SetupSort::default(),
            discovery_finished: true,
        });
        assert!(frame.rows.iter().any(|row| &row.item().action == expected));
        assert!(!frame.rows.iter().any(|row| &row.item().action == absent));
    }
}

#[test]
fn ambiguous_title_match_requires_a_choice_and_back_is_first() -> Result<()> {
    let local = witcher();
    let histories = Histories::from([
        (
            "The Witcher 3: Wild Hunt".into(),
            SnapshotOverview::default(),
        ),
        (
            "Witcher 3 Complete Edition".into(),
            SnapshotOverview::default(),
        ),
    ]);
    let installations = InstallationsConfig::default();
    let matched = matches(
        &local.name,
        Some(&local),
        &installations,
        "repo",
        &histories,
    );
    assert_eq!(matched.len(), 2);
    assert_eq!(trusted_match(&matched), None);
    let _menu = MockQueue::new().select_index(0).select_index(1).guard();
    assert!(matches!(
        choose_history(
            &local.name,
            Some(&local),
            &installations,
            "repo",
            &histories
        )?,
        HistoryChoice::Back
    ));
    assert!(matches!(
        choose_history(&local.name, Some(&local), &installations, "repo", &histories)?,
        HistoryChoice::Use(name) if name == "The Witcher 3: Wild Hunt"
    ));
    Ok(())
}

#[test]
fn unmatched_game_can_start_new_backups_or_search_all() -> Result<()> {
    let histories = Histories::from([("Old backup name".into(), SnapshotOverview::default())]);
    let installations = InstallationsConfig::default();
    let _menu = MockQueue::new()
        .select_index(1)
        .select_index(2)
        .select_index(1)
        .guard();

    assert!(matches!(
        choose_history("New game name", None, &installations, "repo", &histories)?,
        HistoryChoice::New
    ));
    assert!(matches!(
        choose_history("New game name", None, &installations, "repo", &histories)?,
        HistoryChoice::Use(name) if name == "Old backup name"
    ));
    assert_eq!(scripted_responses_remaining(), 0);
    Ok(())
}

#[test]
fn steam_identity_must_be_unique_and_confirmed_choice_is_repository_scoped() {
    let local = witcher();
    let tagged = SnapshotOverview {
        steam_ids: BTreeSet::from([292030]),
        ..Default::default()
    };
    let mut histories = Histories::from([("An old name".into(), tagged.clone())]);
    let mut installations = InstallationsConfig::default();
    let trusted = |installations: &InstallationsConfig, repo: &str, histories: &Histories| {
        trusted_match(&matches(
            &local.name,
            Some(&local),
            installations,
            repo,
            histories,
        ))
        .map(str::to_owned)
    };
    assert_eq!(
        trusted(&installations, "repo", &histories).as_deref(),
        Some("An old name")
    );
    histories.insert("Another history".into(), tagged);
    assert_eq!(trusted(&installations, "repo", &histories), None);
    installations.discovery_links.push(DiscoveryLink {
        repository: "repo".into(),
        discovery_key: discovery_key(&local),
        game_name: "Another history".into(),
    });
    assert_eq!(
        trusted(&installations, "repo", &histories).as_deref(),
        Some("Another history")
    );
    assert_eq!(
        trusted(&installations, "different-repository", &histories),
        None
    );
}

fn local_game(name: &str, key: &str) -> DiscoveredGameRecord {
    DiscoveredGameRecord {
        name: name.into(),
        platform: "Wine".into(),
        platform_short: "Wine".into(),
        unique_key: key.into(),
        launch_hint: None,
        ..witcher()
    }
}

fn game_names<'a>(frame: &'a ChoiceFrame<Row>, locals: &'a [DiscoveredGameRecord]) -> Vec<&'a str> {
    frame
        .rows
        .iter()
        .filter_map(|row| match &row.item().action {
            Action::Local(key) => locals
                .iter()
                .find(|game| &game.unique_key == key)
                .map(|game| game.name.as_str()),
            Action::Existing(name) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn sorting_orders_current_rows_without_waiting_for_discovery_to_finish() {
    let records = vec![
        local_game("Zelda", "local:zelda"),
        local_game("Beta Quest", "local:beta"),
    ];
    let histories = Histories::from([
        ("Alpha Backup".into(), SnapshotOverview::default()),
        ("Yoshi Backup".into(), SnapshotOverview::default()),
    ]);
    let repo_result = Ok(histories);
    let local = LocalScan::with_records(records.clone());
    let config = InstantGameConfig::default();
    let installations = InstallationsConfig::default();

    for (sort, expected) in [
        (
            SetupSort::LocalFirst,
            ["Beta Quest", "Zelda", "Alpha Backup", "Yoshi Backup"],
        ),
        (
            SetupSort::Alphabetical,
            ["Alpha Backup", "Beta Quest", "Yoshi Backup", "Zelda"],
        ),
        (
            SetupSort::RepositoryFirst,
            ["Alpha Backup", "Yoshi Backup", "Beta Quest", "Zelda"],
        ),
    ] {
        let frame = frame(FrameInput {
            config: &config,
            installations: &installations,
            local: &local,
            repo_result: Some(&repo_result),
            cached: None,
            repo_key: "repo",
            scanning_directory: false,
            hide_existing: false,
            sort,
            discovery_finished: false,
        });
        assert_eq!(game_names(&frame, &records), expected, "{sort:?}");
    }
}

#[test]
fn setup_menu_opens_the_sort_chooser_from_ctrl_s() -> Result<()> {
    let config = InstantGameConfig::default();
    let installations = InstallationsConfig::default();
    let local = LocalScan::idle();
    let (_sender, ready) = crossbeam_channel::bounded(0);
    let repo = RepositoryLookup {
        cached: None,
        result: Arc::new(OnceLock::from(Ok(Histories::new()))),
        ready,
        key: "repo".into(),
    };
    let mut cursor = MenuCursor::new();
    let _menu = MockQueue::new().keybind_action("ctrl-s", vec![0]).guard();

    let action = browse(
        &config,
        &installations,
        &local,
        &repo,
        BrowseOptions {
            path: None,
            hide_existing: false,
            sort: SetupSort::default(),
        },
        &mut cursor,
    )?;

    assert_eq!(action, Some(Action::Sort));
    assert_eq!(scripted_responses_remaining(), 0);
    Ok(())
}
