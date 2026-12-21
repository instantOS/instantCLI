use super::game_menu_message;
use anyhow::{Result, anyhow};

use crate::common::display_server::DisplayServer;
use crate::game::launch_command::{LaunchCommand, preview as launch_preview};
use crate::game::platforms::LaunchCommandBuilderContext;
use crate::game::utils::path::{path_selection_to_tilde, prompt_for_save_path};
use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{
    FilePickerScope, FzfSelectable, FzfWrapper, Header, HeaderBuilder, MenuCursor,
    PathInputBuilder, TextEditOutcome, TextEditPrompt, prompt_text_edit,
};
use crate::ui::catppuccin::{colors, format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

use super::state::EditState;

/// How the user wants to input the launch command
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchCommandInputMethod {
    Build,
    CopyFromOther,
    Remove,
    Cancel,
}

#[derive(Clone)]
struct InputMethodItem {
    display: String,
    preview: FzfPreview,
    method: LaunchCommandInputMethod,
}

impl FzfSelectable for InputMethodItem {
    fn fzf_display_text(&self) -> String {
        self.display.clone()
    }

    fn fzf_key(&self) -> String {
        format!("{:?}", self.method)
    }

    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

/// Info about the "other" launch command source, used to offer copying
struct OtherCommandInfo<'a> {
    command: &'a str,
    source_label: &'a str,
}

/// Show a menu to choose between manual input or command builder
fn select_launch_command_input_method(
    current: Option<&str>,
    other: Option<OtherCommandInfo<'_>>,
) -> Result<LaunchCommandInputMethod> {
    let current_display = current.unwrap_or("<not set>");

    let mut items = vec![InputMethodItem {
        display: format!(
            "{} Build launch command",
            format_icon_colored(NerdFont::Rocket, colors::MAUVE)
        ),
        preview: PreviewBuilder::new()
            .header(NerdFont::Rocket, "Build Launch Command")
            .text("Build a launch command interactively.")
            .blank()
            .text("Options include:")
            .bullet("Manual Entry - Type any custom command")
            .bullet("umu-run - Wine/Proton games")
            .bullet("Eden - Nintendo Switch emulator")
            .bullet("Lichii - Nintendo Switch / Switch 2 emulator")
            .bullet("Dolphin Flatpak - GameCube/Wii")
            .bullet("PCSX2 - PlayStation 2 (EmuDeck/Flatpak)")
            .blank()
            .text("The builder validates files and")
            .text("generates a ready-to-use command.")
            .build(),
        method: LaunchCommandInputMethod::Build,
    }];

    if current.is_some() {
        let mut remove_preview = PreviewBuilder::new()
            .header(NerdFont::Trash, "Remove Command")
            .text("Clear the current launch command.")
            .blank()
            .field("Current", current_display);
        if let Some(current) = current {
            let command = LaunchCommand::from_shell(current);
            for detail in launch_preview::details(&command) {
                remove_preview = remove_preview.field_indented(detail.label, &detail.value);
            }
        }
        items.push(InputMethodItem {
            display: format!(
                "{} Remove command",
                format_icon_colored(NerdFont::Trash, colors::RED)
            ),
            preview: remove_preview.build(),
            method: LaunchCommandInputMethod::Remove,
        });
    }

    if let Some(ref info) = other
        && current.is_none()
    {
        let mut copy_preview = PreviewBuilder::new()
            .header(
                NerdFont::Clipboard,
                &format!("Copy from {}", info.source_label),
            )
            .text(&format!(
                "Use the {} command as a starting point.",
                info.source_label,
            ))
            .blank()
            .field("Command", info.command);
        let command = LaunchCommand::from_shell(info.command);
        for detail in launch_preview::details(&command) {
            copy_preview = copy_preview.field_indented(detail.label, &detail.value);
        }
        items.push(InputMethodItem {
            display: format!(
                "{} Copy from {}",
                format_icon_colored(NerdFont::Clipboard, colors::GREEN),
                info.source_label,
            ),
            preview: copy_preview
                .blank()
                .text("The command will be copied into the editor")
                .text("so you can use it as-is or adjust it.")
                .build(),
            method: LaunchCommandInputMethod::CopyFromOther,
        });
    }

    items.push(InputMethodItem {
        display: format!("{} Cancel", format_back_icon()),
        preview: PreviewBuilder::new()
            .header(NerdFont::ArrowLeft, "Cancel")
            .text("Return without making changes.")
            .build(),
        method: LaunchCommandInputMethod::Cancel,
    });

    let result = FzfWrapper::builder()
        .gamepad_navigation(true)
        .header(Header::fancy("How do you want to set the launch command?"))
        .prompt("Method")
        .responsive_layout()
        .items(items)
        .padded()
        .select_one()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(item) => Ok(item.method),
        crate::menu_utils::DialogOutcome::Cancelled => Ok(LaunchCommandInputMethod::Cancel),
    }
}

/// Edit the game name
pub fn edit_name(state: &mut EditState) -> Result<bool> {
    let current_name = &state.game().name.0;

    let result = FzfWrapper::builder()
        .gamepad_navigation(true)
        .prompt("Enter new game name")
        .header(format!("Current name: {}", current_name))
        .query(current_name)
        .input()
        .input_dialog()?;

    let new_name = match result {
        crate::menu_utils::DialogOutcome::Submitted(name) => name,
        crate::menu_utils::DialogOutcome::Cancelled => {
            game_menu_message("Edit cancelled. Name unchanged.")?;
            return Ok(false);
        }
    };

    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        game_menu_message("Name cannot be empty. No changes made.")?;
        return Ok(false);
    }

    if trimmed == current_name {
        game_menu_message("Name unchanged.")?;
        return Ok(false);
    }

    // Check for duplicates
    if state.game_config.games.iter().any(|g| g.name.0 == trimmed) {
        game_menu_message(&format!("A game with name '{}' already exists.", trimmed))?;
        return Ok(false);
    }

    state.game_mut().name.0 = trimmed.to_string();
    game_menu_message(&format!("Name updated to '{}'", trimmed))?;
    Ok(true)
}

/// Edit the game description
pub fn edit_description(state: &mut EditState) -> Result<bool> {
    let current_desc = state.game().description.clone();
    let current_desc_str = current_desc.as_deref();
    let current_display = match current_desc_str {
        Some(value) if !value.trim().is_empty() => value,
        _ => "<not set>",
    };

    let prompt = TextEditPrompt::new("Description", current_desc_str)
        .header(format!("Current description: {}", current_display))
        .ghost("Leave empty to remove");

    OptionalTextEditor::new(prompt, current_desc_str, "Description", |value| {
        state.game_mut().description = value;
    })
    .run()
}

/// Where a selection in the launch command submenu should route
#[derive(Debug, Clone)]
enum LaunchCommandTarget {
    GameConfig,
    Installation,
    CopySharedToClipboard,
    CopyOverrideToClipboard,
    Back,
}

#[derive(Debug, Clone)]
struct LaunchCommandOption {
    display: String,
    preview: String,
    target: LaunchCommandTarget,
}

impl FzfSelectable for LaunchCommandOption {
    fn fzf_display_text(&self) -> String {
        self.display.clone()
    }

    fn fzf_key(&self) -> String {
        self.display.clone()
    }

    fn fzf_preview(&self) -> crate::menu::protocol::FzfPreview {
        crate::menu::protocol::FzfPreview::Text(self.preview.clone())
    }
}

/// Format a raw command for plain-text previews, with structured details
/// appended when the command is recognized.
fn command_preview_value(command: &str) -> String {
    let details = launch_preview::plain_details(&LaunchCommand::from_shell(command));
    if details.is_empty() {
        command.to_string()
    } else {
        format!("{command}\n  {}", details.join("\n  "))
    }
}

/// Build the launch command submenu entries, in display order
fn build_launch_command_menu(
    game_cmd: Option<&str>,
    has_installation: bool,
    inst_cmd: Option<&str>,
) -> Vec<LaunchCommandOption> {
    let game_display = game_cmd.map(command_preview_value);
    let inst_display = inst_cmd.map(command_preview_value);
    let mut options = vec![LaunchCommandOption {
        display: format!(
            "{} Edit shared command (games.toml)",
            format_icon_colored(NerdFont::Edit, colors::BLUE)
        ),
        preview: format!(
            "Edit the launch command in games.toml\n\nCurrent value: {}\n\nThis command is shared across all devices.",
            game_display.as_deref().unwrap_or("<not set>")
        ),
        target: LaunchCommandTarget::GameConfig,
    }];

    if let Some(cmd) = game_cmd {
        options.push(LaunchCommandOption {
            display: format!(
                "{} Copy shared launch command to clipboard",
                format_icon_colored(NerdFont::Clipboard, colors::GREEN)
            ),
            preview: format!(
                "Copy the shared launch command to the clipboard.\n\nCommand: {}\n\nThe menu stays open afterwards.",
                game_display.as_deref().unwrap_or(cmd)
            ),
            target: LaunchCommandTarget::CopySharedToClipboard,
        });
    }

    if has_installation {
        options.push(LaunchCommandOption {
            display: format!(
                "{} Edit device-specific override (installations.toml)",
                format_icon_colored(NerdFont::Desktop, colors::LAVENDER)
            ),
            preview: format!(
                "Edit the launch command override in installations.toml\n\nCurrent value: {}\n\nThis command is device-specific and overrides the shared command.",
                inst_display.as_deref().unwrap_or("<not set>")
            ),
            target: LaunchCommandTarget::Installation,
        });

        if let Some(cmd) = inst_cmd {
            options.push(LaunchCommandOption {
                display: format!(
                    "{} Copy device-specific launch command to clipboard",
                    format_icon_colored(NerdFont::Clipboard, colors::GREEN)
                ),
                preview: format!(
                    "Copy the device-specific launch command override to the clipboard.\n\nCommand: {}\n\nThe menu stays open afterwards.",
                    inst_display.as_deref().unwrap_or(cmd)
                ),
                target: LaunchCommandTarget::CopyOverrideToClipboard,
            });
        }
    }

    options.push(LaunchCommandOption {
        display: format!("{} Back", format_back_icon()),
        preview: "Go back to main menu".to_string(),
        target: LaunchCommandTarget::Back,
    });

    options
}

/// Edit launch command (shows submenu for shared vs installation override)
pub fn edit_launch_command(state: &mut EditState) -> Result<bool> {
    let mut cursor = MenuCursor::new();

    loop {
        let game_cmd = state
            .game()
            .launch_command
            .as_ref()
            .map(ToString::to_string);
        let inst_cmd = state
            .installation()
            .and_then(|i| i.launch_command.as_ref().map(ToString::to_string));

        let options = build_launch_command_menu(
            game_cmd.as_deref(),
            state.installation_index.is_some(),
            inst_cmd.as_deref(),
        );

        let mut builder = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header("Choose which launch command to edit")
            .responsive_layout();

        if let Some(index) = cursor.initial_index(&options) {
            builder = builder.initial_index(index);
        }

        let selection = builder.items(options.clone()).padded().select_one()?;

        match selection {
            crate::menu_utils::DialogOutcome::Submitted(option) => {
                cursor.update(&option, &options);
                match option.target {
                    LaunchCommandTarget::GameConfig => return edit_game_launch_command(state),
                    LaunchCommandTarget::Installation => {
                        return edit_installation_launch_command(state);
                    }
                    // Copy actions stay in the menu so several commands
                    // can be copied in one visit.
                    LaunchCommandTarget::CopySharedToClipboard => {
                        copy_launch_command_to_clipboard("Shared", game_cmd.as_deref())?;
                    }
                    LaunchCommandTarget::CopyOverrideToClipboard => {
                        copy_launch_command_to_clipboard("Device-specific", inst_cmd.as_deref())?;
                    }
                    LaunchCommandTarget::Back => return Ok(false),
                }
            }
            crate::menu_utils::DialogOutcome::Cancelled => return Ok(false),
        }
    }
}

/// Copy a launch command to the system clipboard and confirm the result
fn copy_launch_command_to_clipboard(label: &str, command: Option<&str>) -> Result<()> {
    let Some(command) = command else {
        game_menu_message(&format!("{label} launch command is not set."))?;
        return Ok(());
    };

    let display_server = DisplayServer::detect();
    match crate::assist::utils::copy_to_clipboard(command.as_bytes(), &display_server) {
        Ok(()) => game_menu_message(&format!(
            "{} {label} launch command copied to clipboard:\n\n{}",
            char::from(NerdFont::Check),
            command
        ))?,
        Err(error) => game_menu_message(&format!(
            "{} Failed to copy to clipboard: {error}\n\nEnsure wl-copy (Wayland) or xclip (X11) is installed.",
            char::from(NerdFont::CrossCircle)
        ))?,
    }

    Ok(())
}

/// Edit the shared launch command in games.toml
fn edit_game_launch_command(state: &mut EditState) -> Result<bool> {
    let current_owned = state
        .game()
        .launch_command
        .as_ref()
        .map(ToString::to_string);
    let current = current_owned.as_deref();

    let inst_cmd_owned = state
        .installation()
        .and_then(|i| i.launch_command.as_ref().map(ToString::to_string));
    let other = inst_cmd_owned.as_deref().map(|cmd| OtherCommandInfo {
        command: cmd,
        source_label: "device-specific override",
    });
    let mut context = LaunchCommandBuilderContext::from_game(
        state.installation().and_then(|install| {
            install
                .saves
                .as_ref()
                .map(|saves| saves.save_path.as_path())
        }),
        state.game().launch_command.as_ref().or_else(|| {
            state
                .installation()
                .and_then(|install| install.launch_command.as_ref())
        }),
    );

    context.add_discovery_hint(state.discovery_launch_hint.as_ref());

    match select_launch_command_input_method(current, other)? {
        LaunchCommandInputMethod::Build => {
            match crate::game::platforms::build_launch_command_with_context(Some(&context))? {
                Some(command) => {
                    state.game_mut().launch_command = Some(command.clone());
                    game_menu_message(&format!(
                        "{} Launch command set in games.toml:\n\n{}",
                        char::from(NerdFont::Check),
                        command
                    ))?;
                    Ok(true)
                }
                None => Ok(false),
            }
        }
        LaunchCommandInputMethod::CopyFromOther => {
            let source = inst_cmd_owned.as_deref();
            let header = format!(
                "Copied from device-specific override: {}",
                source.unwrap_or("<not set>")
            );
            OptionalTextEditor::new(
                TextEditPrompt::new("Launch command", source)
                    .header(header)
                    .ghost("Leave empty to cancel"),
                None,
                "Launch command",
                |value| state.game_mut().launch_command = value.map(LaunchCommand::from_shell),
            )
            .suffix("in games.toml")
            .run()
        }
        LaunchCommandInputMethod::Remove => {
            // Ask for confirmation before removing
            match FzfWrapper::builder().gamepad_navigation(true)
                .confirm(format!(
                    "{} Remove launch command from games.toml?\n\nThis will remove the shared command used across all devices.",
                    char::from(NerdFont::Trash)
                ))
                .yes_text("Remove Command")
                .no_text("Keep Command")
                .default_no()
                .confirm_dialog()?
            {
                crate::menu_utils::ConfirmResult::Yes => {
                    state.game_mut().launch_command = None;
                    game_menu_message("Launch command removed from games.toml")?;
                    Ok(true)
                }
                crate::menu_utils::ConfirmResult::No | crate::menu_utils::ConfirmResult::Cancelled => Ok(false),
            }
        }
        LaunchCommandInputMethod::Cancel => Ok(false),
    }
}

/// Edit the installation-specific launch command override
fn edit_installation_launch_command(state: &mut EditState) -> Result<bool> {
    if state.installation().is_none() {
        return Err(anyhow!("No installation found for this game"));
    }

    let current_owned = state
        .installation()
        .and_then(|install| install.launch_command.as_ref().map(ToString::to_string));
    let current = current_owned.as_deref();

    let game_cmd_owned = state
        .game()
        .launch_command
        .as_ref()
        .map(ToString::to_string);
    let other = game_cmd_owned.as_deref().map(|cmd| OtherCommandInfo {
        command: cmd,
        source_label: "shared command",
    });
    let mut context = LaunchCommandBuilderContext::from_game(
        state.installation().and_then(|install| {
            install
                .saves
                .as_ref()
                .map(|saves| saves.save_path.as_path())
        }),
        state
            .installation()
            .and_then(|install| install.launch_command.as_ref())
            .or_else(|| state.game().launch_command.as_ref()),
    );

    context.add_discovery_hint(state.discovery_launch_hint.as_ref());

    match select_launch_command_input_method(current, other)? {
        LaunchCommandInputMethod::Build => {
            match crate::game::platforms::build_launch_command_with_context(Some(&context))? {
                Some(command) => {
                    if let Some(installation) = state.installation_mut() {
                        installation.launch_command = Some(command.clone());
                    }
                    game_menu_message(&format!(
                        "{} Launch command override set in installations.toml:\n\n{}",
                        char::from(NerdFont::Check),
                        command
                    ))?;
                    Ok(true)
                }
                None => Ok(false),
            }
        }
        LaunchCommandInputMethod::CopyFromOther => {
            let source = game_cmd_owned.as_deref();
            let header = format!(
                "Copied from shared command: {}",
                source.unwrap_or("<not set>")
            );
            OptionalTextEditor::new(
                TextEditPrompt::new("Launch command override", source)
                    .header(header)
                    .ghost("Leave empty to cancel"),
                None,
                "Launch command override",
                |value| {
                    if let Some(installation) = state.installation_mut() {
                        installation.launch_command = value.map(LaunchCommand::from_shell);
                    }
                },
            )
            .suffix("in installations.toml")
            .run()
        }
        LaunchCommandInputMethod::Remove => {
            // Ask for confirmation before removing
            match FzfWrapper::builder().gamepad_navigation(true)
                .confirm(format!(
                    "{} Remove launch command override from installations.toml?\n\nThis will remove the device-specific override.",
                    char::from(NerdFont::Trash)
                ))
                .yes_text("Remove Override")
                .no_text("Keep Override")
                .default_no()
                .confirm_dialog()?
            {
                crate::menu_utils::ConfirmResult::Yes => {
                    if let Some(installation) = state.installation_mut() {
                        installation.launch_command = None;
                    }
                    game_menu_message("Launch command override removed from installations.toml")?;
                    Ok(true)
                }
                crate::menu_utils::ConfirmResult::No | crate::menu_utils::ConfirmResult::Cancelled => Ok(false),
            }
        }
        LaunchCommandInputMethod::Cancel => Ok(false),
    }
}

/// Edit the save path
pub fn edit_save_path(state: &mut EditState) -> Result<bool> {
    let installation = state
        .installation()
        .ok_or_else(|| anyhow!("No installation found for this game on this device"))?;

    let current_path = &installation.owned()?.save_path;
    let current_path_str = if current_path.as_path().as_os_str().is_empty() {
        "<not set>".to_string()
    } else {
        current_path.display_string()
    };

    match prompt_for_save_path(&state.game().name.0, Some(current_path), || {
        let mut path_builder = PathInputBuilder::new()
            .header(
                HeaderBuilder::new(NerdFont::Folder, "Choose new save path")
                    .field("Current", &current_path_str)
                    .build(),
            )
            .manual_prompt(format!(
                "{} Enter the new save path:",
                char::from(NerdFont::Edit)
            ))
            .scope(FilePickerScope::FilesAndDirectories)
            .picker_hint(format!(
                "{} Select the file or directory to use for save data",
                char::from(NerdFont::Info)
            ))
            .manual_option_label(format!("{} Type an exact path", char::from(NerdFont::Edit)))
            .picker_option_label(format!(
                "{} Browse and choose a path",
                char::from(NerdFont::FolderOpen)
            ));

        if !current_path.as_path().as_os_str().is_empty() {
            path_builder = path_builder.start_path(current_path.as_path());
        }

        let path_selection = path_builder.choose()?;
        path_selection_to_tilde(path_selection)
    })? {
        Some(new_path) => {
            if new_path.as_path() == current_path.as_path() {
                game_menu_message("Save path unchanged.")?;
                Ok(false)
            } else {
                state
                    .installation_mut()
                    .ok_or_else(|| anyhow!("Installation disappeared"))?
                    .owned_mut()?
                    .save_path = new_path;
                state.mark_dirty();
                game_menu_message("Save path updated")?;
                Ok(true)
            }
        }
        None => {
            game_menu_message("Save path unchanged.")?;
            Ok(false)
        }
    }
}

struct OptionalTextEditor<'a, F: FnMut(Option<String>)> {
    prompt: TextEditPrompt<'a>,
    current: Option<&'a str>,
    field_name: &'a str,
    setter: F,
    suffix: Option<&'a str>,
}

impl<'a, F: FnMut(Option<String>)> OptionalTextEditor<'a, F> {
    fn new(
        prompt: TextEditPrompt<'a>,
        current: Option<&'a str>,
        field_name: &'a str,
        setter: F,
    ) -> Self {
        Self {
            prompt,
            current,
            field_name,
            setter,
            suffix: None,
        }
    }

    fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = Some(suffix);
        self
    }

    fn run(mut self) -> Result<bool> {
        let field = self.field_name;
        let suffix = self.suffix.map(|s| format!(" {s}")).unwrap_or_default();

        match prompt_text_edit(self.prompt)? {
            TextEditOutcome::Cancelled => {
                game_menu_message(&format!("Edit cancelled. {field} unchanged."))?;
                Ok(false)
            }
            TextEditOutcome::Unchanged => {
                game_menu_message(&format!("{field} unchanged."))?;
                Ok(false)
            }
            TextEditOutcome::Updated(value) => {
                if value.is_none() && self.current.is_none() {
                    game_menu_message(&format!("{field} already empty."))?;
                    return Ok(false);
                }

                let is_clearing = value.is_none();
                (self.setter)(value);
                if is_clearing {
                    game_menu_message(&format!("{field} removed{suffix}"))?;
                } else {
                    game_menu_message(&format!("{field} updated{suffix}"))?;
                }
                Ok(true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::game::config::{
        Game, GameInstallation, GameName, InstallationsConfig, InstantGameConfig, PathContentKind,
    };
    use crate::menu_utils::MockQueue;
    use std::path::PathBuf;

    fn edit_state(game_cmd: Option<&str>, inst_cmd: Option<&str>) -> EditState {
        let mut game = Game::new("Test Game");
        game.launch_command = game_cmd.map(LaunchCommand::from_shell);

        let game_config = InstantGameConfig {
            games: vec![game],
            ..Default::default()
        };

        let installations = if inst_cmd.is_some() {
            let mut installation = GameInstallation::with_kind(
                GameName("Test Game".to_string()),
                TildePath::new(PathBuf::from("/tmp/saves")),
                PathContentKind::Directory,
            );
            installation.launch_command = inst_cmd.map(LaunchCommand::from_shell);
            InstallationsConfig {
                installations: vec![installation],
                ..Default::default()
            }
        } else {
            InstallationsConfig {
                installations: Vec::new(),
                ..Default::default()
            }
        };

        EditState::new(
            game_config,
            installations,
            0,
            if inst_cmd.is_some() { Some(0) } else { None },
        )
    }

    #[test]
    fn menu_offers_copy_actions_below_each_edit_entry() {
        let options = build_launch_command_menu(Some("shared_cmd"), true, Some("override_cmd"));

        let displays: Vec<&str> = options
            .iter()
            .map(|option| option.display.as_str())
            .collect();

        assert_eq!(displays.len(), 5);
        assert!(displays[0].contains("Edit shared command"));
        assert!(displays[1].contains("Copy shared launch command to clipboard"));
        assert!(displays[2].contains("Edit device-specific override"));
        assert!(displays[3].contains("Copy device-specific launch command to clipboard"));
        assert!(displays[4].contains("Back"));
        assert!(matches!(
            options[1].target,
            LaunchCommandTarget::CopySharedToClipboard
        ));
        assert!(matches!(
            options[3].target,
            LaunchCommandTarget::CopyOverrideToClipboard
        ));
    }

    #[test]
    fn edit_entries_leave_command_values_to_the_preview() {
        let options = build_launch_command_menu(Some("shared_cmd"), true, Some("override_cmd"));

        // The current values belong in the preview pane, not the item labels
        assert!(!options[0].display.contains("shared_cmd"));
        assert!(options[0].preview.contains("shared_cmd"));
        assert!(!options[2].display.contains("override_cmd"));
        assert!(options[2].preview.contains("override_cmd"));
    }

    #[test]
    fn copy_actions_hidden_when_commands_unset() {
        let options = build_launch_command_menu(None, false, None);

        assert_eq!(options.len(), 2);
        assert!(options[0].display.contains("Edit shared command"));
        assert!(matches!(options[1].target, LaunchCommandTarget::Back));
    }

    #[test]
    fn selecting_copy_shared_reopens_menu_instead_of_leaving() {
        let mut state = edit_state(Some("shared_cmd"), None);

        // 1. Pick "Copy shared launch command to clipboard" (index 1)
        // 2. Ack the copy confirmation message
        // 3. Pick "Back" (index 2) on the reopened menu
        let _guard = MockQueue::new()
            .select_index(1)
            .message_ack()
            .select_index(2)
            .guard();

        let result = edit_launch_command(&mut state).unwrap();

        assert!(!result);
        assert!(!state.is_dirty());
    }

    #[test]
    fn selecting_copy_override_reopens_menu_instead_of_leaving() {
        let mut state = edit_state(Some("shared_cmd"), Some("override_cmd"));

        // 1. Pick "Copy device-specific launch command to clipboard" (index 3)
        // 2. Ack the copy confirmation message
        // 3. Pick "Back" (index 4) on the reopened menu
        let _guard = MockQueue::new()
            .select_index(3)
            .message_ack()
            .select_index(4)
            .guard();

        let result = edit_launch_command(&mut state).unwrap();

        assert!(!result);
        assert!(!state.is_dirty());
    }
}
