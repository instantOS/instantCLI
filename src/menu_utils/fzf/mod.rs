//! FZF wrapper for modern fzf versions
//!
//! This module targets fzf 0.71 or newer.
//!
//! ## Version Requirements
//!
//! If fzf fails with "unknown option" or similar errors indicating an old version,
//! the program will exit with a message directing the user to upgrade fzf.
//! We recommend using `mise` for managing fzf versions.
//!
//! ## Environment Handling
//!
//! All fzf invocations clear `FZF_DEFAULT_OPTS` to avoid conflicts with user/system-wide
//! settings that may contain unsupported options.

mod builder;
mod gamepad;
mod handoff;
mod header;
mod keybind;
mod live;
mod preview;
mod row;
mod theme;
mod types;
mod utils;
mod wrapper;

// Re-export public API
pub(crate) use builder::FzfBuilder;
pub use builder::ItemSelection;
pub(crate) use handoff::SelectionHandoff;
pub use header::HeaderBuilder;
pub use live::{ChoiceFrame, ChoiceRow, ChoiceUpdates, LiveSelection};
pub(crate) use types::styled_separator_label;
pub use types::{
    ChecklistAction, ChecklistResult, ConfirmResult, DecodedStreamingMenuItem, DialogOutcome,
    FzfSelectable, GamepadButton, Header, MenuItem, MenuKey, MenuKeybind, MenuSelection,
    StreamingCommand, StreamingMenuItem, default_fzf_key,
};
pub(crate) use utils::fallback_preview_columns;

// Re-export main user-facing types
pub use wrapper::FzfWrapper;
