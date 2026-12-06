use std::collections::BTreeSet;

use anyhow::Result;

use crate::game::config::{DiscoveryLink, InstallationsConfig};
use crate::game::games::discover::DiscoveredGameRecord;
use crate::game::platforms::discovery::DiscoveryLaunchHint;
use crate::game::setup::catalog::{Histories, discovery_key};
use crate::game::setup::restic::SnapshotOverview;
use crate::menu_utils::MockQueue;

use super::model::{matches, trusted_match};
use super::view::{HistoryChoice, choose_history};

fn witcher() -> DiscoveredGameRecord {
    DiscoveredGameRecord {
        name: "Witcher 3".into(),
        platform: "Steam".into(),
        platform_short: "Steam".into(),
        unique_key: "steam:292030".into(),
        launch_hint: Some(DiscoveryLaunchHint::Steam { app_id: 292030 }),
        save_path: None,
        game_path: None,
        prefix_path: None,
        existing: false,
        tracked_name: None,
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
