//! In-process interactive UI primitives for InstantCLI features.
//!
//! Use [`FzfWrapper`] when a feature should render in the caller's current
//! terminal. Use [`crate::menu::client::HostedMenuClient`] when the interaction
//! should be hosted outside that terminal. User cancellation is returned as a
//! [`DialogOutcome`]; renderer failures are returned through `anyhow::Result`.

mod cursor;
mod file_picker;
mod fzf;
mod gamepad;
mod keychord;
mod mock;
mod path_input;
pub(crate) mod process;
mod slider;
mod sort;
mod text_input;
mod yazi_controller;

pub(crate) const MIN_FZF_VERSION: (u32, u32, u32) = (0, 71, 0);

pub use crate::ui::preview::FzfPreview;
pub use cursor::MenuCursor;
pub use file_picker::{FilePickerBuilder, FilePickerScope};
pub use fzf::{
    ChecklistAction, ChecklistResult, ChoiceFrame, ChoiceRow, ChoiceUpdates, ConfirmResult,
    DecodedStreamingMenuItem, DialogOutcome, FzfSelectable, FzfWrapper, Header, HeaderBuilder,
    ItemSelection, LiveSelection, MenuItem, MenuKey, MenuKeybind, MenuSelection, StreamingCommand,
    StreamingMenuItem, default_fzf_key,
};
pub(crate) use fzf::{
    FzfBuilder, SelectionHandoff, fallback_preview_columns, styled_separator_label,
};
pub use gamepad::GamepadButton;
pub use keychord::{KeyChord, KeyChordAction, KeyChordChild, KeyChordNode};
pub use path_input::{PathInputBuilder, PathInputSelection, SuggestionProducer};
pub use slider::{SliderCommand, SliderConfig};
pub use sort::{MenuSort, SortRequested, choose_sort, compare_names, sort_keybind};
pub use text_input::{TextEditOutcome, TextEditPrompt, prompt_text_edit};
pub(crate) use yazi_controller::YaziController;

#[cfg(test)]
pub use mock::MockQueue;
#[cfg(test)]
pub use mock::scripted_responses_remaining;
