//! Game discovery modules for different emulators
//!
//! Each submodule scans filesystem locations used by a specific emulator
//! to discover games/saves that can be tracked.

pub mod azahar;
pub mod epic;
pub mod faugus;
mod launch_hint;
pub(crate) mod memcard;
pub(super) mod pcsx2;
pub(crate) mod prefix;
pub mod steam;
pub(super) mod switch;
mod utils;
pub use launch_hint::{DiscoveryLaunchHint, EmulatorSaveSource};
pub mod wine;

use std::path::PathBuf;

use anyhow::Result;

use crate::game::launch_command::EmulatorPlatform;
use crate::menu::protocol::FzfPreview;

/// Common trait for discovered games across different emulators
pub trait DiscoveredGame: std::fmt::Debug {
    fn display_name(&self) -> &str;
    fn save_path(&self) -> Option<&PathBuf>;
    /// Manifest title when setup needs the user to confirm the save association.
    fn possible_save_title(&self) -> Option<&str> {
        None
    }
    fn game_path(&self) -> Option<&PathBuf>;
    fn title_id(&self) -> Option<&str> {
        None
    }
    fn prefix_path(&self) -> Option<&PathBuf> {
        None
    }
    fn launch_hint(&self) -> Option<DiscoveryLaunchHint> {
        self.prefix_path().map(|prefix| DiscoveryLaunchHint::Wine {
            prefix: prefix.clone(),
        })
    }
    fn platform_name(&self) -> &'static str;
    fn platform_short(&self) -> &'static str;
    fn unique_key(&self) -> String;
    fn is_existing(&self) -> bool;
    fn tracked_name(&self) -> Option<&str>;

    /// Mark this game as already tracked under the given name
    fn set_existing(&mut self, tracked_name: String);

    fn build_preview(&self) -> FzfPreview;
    fn clone_box(&self) -> Box<dyn DiscoveredGame>;
}

impl Clone for Box<dyn DiscoveredGame> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverySource {
    Switch,
    Lichii,
    Ps2,
    Ps1,
    ThreeDs,
    Epic,
    Steam,
    Faugus,
    Wine,
}

pub const DEFAULT_DISCOVERY_SOURCES: [DiscoverySource; 9] = [
    DiscoverySource::Switch,
    DiscoverySource::Lichii,
    DiscoverySource::Ps2,
    DiscoverySource::Ps1,
    DiscoverySource::ThreeDs,
    DiscoverySource::Epic,
    DiscoverySource::Steam,
    DiscoverySource::Faugus,
    DiscoverySource::Wine,
];

pub fn active_sources(sources: &[DiscoverySource]) -> &[DiscoverySource] {
    if sources.is_empty() {
        &DEFAULT_DISCOVERY_SOURCES
    } else {
        sources
    }
}

fn emit_discovered_games<T, F>(
    is_installed: fn() -> bool,
    discover: fn() -> Result<Vec<T>>,
    mut on_game: F,
) -> Result<()>
where
    T: DiscoveredGame + 'static,
    F: FnMut(Box<dyn DiscoveredGame>) -> Result<()>,
{
    if !is_installed() {
        return Ok(());
    }

    for game in discover()? {
        on_game(Box::new(game))?;
    }

    Ok(())
}

fn source_label(source: DiscoverySource) -> &'static str {
    match source {
        DiscoverySource::Switch => "Scanning Nintendo Switch saves",
        DiscoverySource::Lichii => "Scanning Lichii saves",
        DiscoverySource::Ps2 => "Scanning PCSX2 games",
        DiscoverySource::Ps1 => "Scanning PS1 saves",
        DiscoverySource::ThreeDs => "Scanning 3DS saves",
        DiscoverySource::Epic => "Scanning Epic Games prefixes",
        DiscoverySource::Steam => "Scanning Steam Proton prefixes",
        DiscoverySource::Faugus => "Scanning Faugus Launcher prefixes",
        DiscoverySource::Wine => "Scanning generic Wine prefixes",
    }
}

pub enum DiscoveryEvent {
    SourceStarted {
        index: usize,
        total: usize,
        label: &'static str,
    },
    GameFound(Box<dyn DiscoveredGame>),
}

pub fn discover_selected_events<F>(sources: &[DiscoverySource], mut on_event: F) -> Result<()>
where
    F: FnMut(DiscoveryEvent) -> Result<()>,
{
    let active_sources = active_sources(sources);
    let total = active_sources.len();

    for (index, source) in active_sources.iter().copied().enumerate() {
        on_event(DiscoveryEvent::SourceStarted {
            index,
            total,
            label: source_label(source),
        })?;

        match source {
            DiscoverySource::Switch | DiscoverySource::Lichii => {
                let platform = match source {
                    DiscoverySource::Lichii => EmulatorPlatform::Lichii,
                    _ => EmulatorPlatform::Eden,
                };
                for game in switch::discover(platform) {
                    on_event(DiscoveryEvent::GameFound(Box::new(game)))?;
                }
            }
            DiscoverySource::Ps2 => {
                for game in pcsx2::discover()? {
                    on_event(DiscoveryEvent::GameFound(Box::new(game)))?;
                }
            }
            DiscoverySource::Ps1 => {
                for card in
                    memcard::discover(crate::game::launch_command::EmulatorPlatform::DuckStation)?
                {
                    on_event(DiscoveryEvent::GameFound(Box::new(card)))?;
                }
            }
            DiscoverySource::ThreeDs => emit_discovered_games(
                azahar::is_azahar_installed,
                azahar::discover_azahar_games,
                &mut |game| on_event(DiscoveryEvent::GameFound(game)),
            )?,
            DiscoverySource::Epic => {
                epic::stream_discover_epic_games(|game| {
                    on_event(DiscoveryEvent::GameFound(Box::new(game)))
                })?;
            }
            DiscoverySource::Steam => {
                if steam::is_steam_installed() {
                    steam::stream_discover_steam_games(|game| {
                        on_event(DiscoveryEvent::GameFound(Box::new(game)))
                    })?;
                }
            }
            DiscoverySource::Faugus => emit_discovered_games(
                faugus::is_faugus_installed,
                faugus::discover_faugus_games,
                &mut |game| on_event(DiscoveryEvent::GameFound(game)),
            )?,
            DiscoverySource::Wine => {
                if wine::is_wine_installed() {
                    wine::stream_discover_wine_games(|game| {
                        on_event(DiscoveryEvent::GameFound(Box::new(game)))
                    })?;
                }
            }
        }
    }

    Ok(())
}
