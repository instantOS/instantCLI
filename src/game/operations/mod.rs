pub mod desktop;
pub mod exec;
pub mod launch;
pub mod steam;
pub mod sync;
mod ui_dialog;

pub use exec::exec_game_command;
pub use launch::launch_game;
pub use sync::sync_game_saves;

/// Name used for the game menu's own Steam shortcut and desktop entry.
pub const GAME_MENU_SHORTCUT_NAME: &str = "ins game menu";
