use anyhow::{Result, anyhow};

use crate::common::progress::create_spinner;
use crate::game::operations::steam::{self, FileWriteAccess, FileWriteBlocker};
use crate::menu_utils::{ConfirmResult, FzfWrapper};
use crate::ui::{OutputFormat, get_output_format};

use super::game_menu_message;

fn with_spinner<T>(message: &str, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    if get_output_format() == OutputFormat::Json {
        return operation();
    }
    let spinner = create_spinner(message.to_string());
    let result = operation();
    spinner.finish_and_clear();
    result
}

pub(super) enum MutationOutcome<T> {
    Applied { value: T, restarted: bool },
}

fn blocker_message(blocker: FileWriteBlocker) -> &'static str {
    match blocker {
        FileWriteBlocker::GameMode => {
            "Steam shortcut and collection changes are unavailable in Game Mode.\n\n\
             Steam cannot be safely closed and restarted from Game Mode. Switch to Desktop Mode, \
             open a terminal, and run `ins game menu` there, then try again."
        }
        FileWriteBlocker::LaunchedFromSteam => {
            "This menu was launched by Steam, so closing Steam would terminate it.\n\n\
             Exit Steam, then run `ins game menu` from a terminal in Desktop Mode and try again."
        }
        FileWriteBlocker::ActiveGame => {
            "A Steam game is currently running.\n\nClose the running game and try again."
        }
        FileWriteBlocker::Unknown => {
            "Could not verify whether a Steam game is running.\n\n\
             Close Steam or any running games and try again."
        }
    }
}

/// Run a Steam file mutation under the runtime safety policy.
///
/// In Desktop Mode, if Steam is running standalone with no active game, the
/// user can explicitly confirm closing Steam, applying the change, and reopening
/// it. Game Mode, Steam-launched processes, and active games are refused.
pub(super) fn run_steam_mutation<T>(
    context: &str,
    operation: impl FnOnce() -> Result<T>,
) -> Result<Option<MutationOutcome<T>>> {
    match steam::file_write_access() {
        FileWriteAccess::Ready => Ok(Some(MutationOutcome::Applied {
            value: operation()?,
            restarted: false,
        })),
        FileWriteAccess::Blocked(blocker) => {
            game_menu_message(blocker_message(blocker))?;
            Ok(None)
        }
        FileWriteAccess::NeedsRestart => {
            let confirmed = FzfWrapper::builder()
                .gamepad_navigation(true)
                .confirm(format!(
                    "Steam is currently running.\n\n{context}\n\n\
                     Steam must be closed while shortcuts and collections are updated. \
                     Close Steam, apply the changes, and reopen Steam?"
                ))
                .yes_text("Restart Steam & Apply")
                .no_text("Cancel")
                .default_no()
                .confirm_dialog()?
                == ConfirmResult::Yes;
            if !confirmed {
                return Ok(None);
            }

            let restart = with_spinner(
                "Closing Steam...",
                steam::DesktopSteamRestart::close_for_update,
            )?;
            let result = operation();
            let reopen_result = with_spinner("Starting Steam...", || restart.reopen());
            match (result, reopen_result) {
                (Ok(value), Ok(())) => Ok(Some(MutationOutcome::Applied {
                    value,
                    restarted: true,
                })),
                (Ok(_), Err(error)) => Err(anyhow!(
                    "Changes were applied, but Steam could not be reopened: {error:#}"
                )),
                (Err(error), Ok(())) => Err(error),
                (Err(error), Err(reopen_error)) => Err(anyhow!(
                    "{error:#}\n\nSteam could also not be reopened: {reopen_error:#}"
                )),
            }
        }
    }
}
