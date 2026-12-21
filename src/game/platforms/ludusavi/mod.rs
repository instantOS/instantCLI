//! Ludusavi manifest integration for wine prefix save discovery
//!
//! Downloads and caches the Ludusavi manifest, then scans wine prefixes
//! to discover save games by matching manifest paths against actual
//! filesystem contents — no game name matching required.

mod cache;
pub mod manifest;
mod scanner;
pub mod types;

pub(crate) use scanner::collect_matching_prefix_saves;
pub use scanner::{
    WinePrefixScanOptions, collect_primary_wine_prefix_saves,
    collect_primary_wine_prefix_saves_with, collect_wine_prefix_saves, stream_wine_prefix_saves,
};
pub use types::{DiscoveredWineSave, choose_primary_save};
