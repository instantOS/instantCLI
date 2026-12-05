use super::add::AddGameOptions;
use super::discover::MenuSelectionPayload;
use super::manager::GameCreationContext;
use crate::common::shell::resolve_current_binary;
use crate::menu_utils::{
    DecodedStreamingMenuItem, DialogOutcome, FilePickerScope, FzfWrapper, Header, HeaderBuilder,
    MenuKey, MenuKeybind, PathInputBuilder, PathInputSelection, StreamingCommand,
    StreamingMenuItem,
};
use crate::ui::catppuccin::{colors, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;
use anyhow::{Result, anyhow};

pub(super) enum EmulatorPrefillResult {
    Continue(AddGameOptions),
    OpenGameMenu(String),
    SetupTrackedGame {
        game_name: String,
        discovered_save_path: Option<String>,
    },
    OpenPrefilledAddEditor(AddGameOptions),
    OpenPrefilledSharedAddEditor {
        options: AddGameOptions,
        group: String,
    },
    Cancelled,
}

fn manual_menu_row() -> Result<String> {
    manual_menu_item()
        .preview(
            PreviewBuilder::new()
                .header(NerdFont::Edit, "Manual Entry")
                .text("Enter game details manually.")
                .blank()
                .text("You will be prompted for:")
                .bullet("Game name")
                .bullet("Description (optional)")
                .bullet("Launch command builder (optional)")
                .bullet("Save data path")
                .build(),
        )
        .encode()
}

fn scan_directory_menu_row() -> Result<String> {
    scan_directory_menu_item()
        .preview(
            PreviewBuilder::new()
                .header(NerdFont::FolderOpen, "Scan Directory")
                .text("Choose a directory or Wine prefix to scan for saves.")
                .blank()
                .text("This runs `ins game discover <path>` and shows only")
                .text("the discovered games from that target location.")
                .build(),
        )
        .encode()
}

fn manual_menu_item() -> StreamingMenuItem<MenuSelectionPayload> {
    StreamingMenuItem::new(
        "manual",
        "manual",
        format!(
            "{} Enter a new game manually",
            format_icon_colored(NerdFont::Edit, colors::BLUE)
        ),
        MenuSelectionPayload {
            existing: false,
            display_name: None,
            tracked_name: None,
            save_path: None,
            game_path: None,
            launch_hint: None,
            platform_short: None,
        },
    )
}

fn scan_directory_menu_item() -> StreamingMenuItem<MenuSelectionPayload> {
    StreamingMenuItem::new(
        "scan-directory",
        "scan-directory",
        format!(
            "{} Scan a directory for games",
            format_icon_colored(NerdFont::FolderOpen, colors::TEAL)
        ),
        MenuSelectionPayload {
            existing: false,
            display_name: None,
            tracked_name: None,
            save_path: None,
            game_path: None,
            launch_hint: None,
            platform_short: None,
        },
    )
}

fn back_menu_row() -> Result<String> {
    StreamingMenuItem::new(
        "back",
        "back",
        format!("{} Back", char::from(NerdFont::ArrowLeft)),
        MenuSelectionPayload {
            existing: false,
            display_name: None,
            tracked_name: None,
            save_path: None,
            game_path: None,
            launch_hint: None,
            platform_short: None,
        },
    )
    .preview(
        PreviewBuilder::new()
            .header(NerdFont::ArrowLeft, "Back")
            .text("Return to the previous add-game menu.")
            .build(),
    )
    .encode()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToggleHidden;

fn add_menu_keybinds(hide_existing: bool) -> Result<Vec<MenuKeybind<ToggleHidden>>> {
    Ok(vec![MenuKeybind::new(
        // Ctrl-H is fzf's backward-delete-char on terminals that send
        // backspace as 0x08, so use Alt-H for the filter toggle.
        MenuKey::new("alt-h")?,
        if hide_existing {
            "show added"
        } else {
            "hide added"
        },
        ToggleHidden,
    )])
}

pub(super) fn maybe_prefill_from_emulators(
    options: AddGameOptions,
    context: &GameCreationContext,
) -> Result<EmulatorPrefillResult> {
    let mut hide_existing = false;

    loop {
        let keybinds = add_menu_keybinds(hide_existing)?;
        let mut header = HeaderBuilder::new(NerdFont::Gamepad, "Games").field(
            "Added games",
            if hide_existing { "hidden" } else { "shown" },
        );

        if hide_existing {
            header = header.subtitle("Already added games are hidden.");
        }

        let result = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(header.build())
            .prompt("Select")
            .responsive_layout()
            .command::<MenuSelectionPayload, _>(build_discover_command(
                None,
                options.no_cache,
                hide_existing,
            ))
            .initial_rows(format!(
                "{}\n{}",
                scan_directory_menu_row()?,
                manual_menu_row()?
            ))
            .keybinds(&keybinds)
            .select()?;

        match result {
            DialogOutcome::Submitted(selection) => {
                if selection.action.is_some() {
                    hide_existing = !hide_existing;
                    continue;
                }

                let Some(row) = selection.items.into_iter().next() else {
                    continue;
                };
                match parse_discovery_selection(row)? {
                    SelectedDiscovery::ManualEntry => {
                        return Ok(EmulatorPrefillResult::Continue(options));
                    }
                    SelectedDiscovery::ScanDirectory => {
                        let Some(scan_path) = prompt_scan_directory()? else {
                            continue;
                        };

                        match select_from_scanned_directory(
                            &scan_path,
                            context,
                            options.no_cache,
                            &mut hide_existing,
                        )? {
                            DirectoryScanResult::Back => continue,
                            DirectoryScanResult::Resolved(result) => return Ok(result),
                        }
                    }
                    SelectedDiscovery::DiscoveredGame(payload) => {
                        return resolve_discovered_selection(payload, context, options.no_cache);
                    }
                    SelectedDiscovery::Back => continue,
                }
            }
            DialogOutcome::Cancelled => {
                return Ok(EmulatorPrefillResult::Cancelled);
            }
        }
    }
}

fn build_discover_command(
    scan_path: Option<&str>,
    no_cache: bool,
    hide_existing: bool,
) -> StreamingCommand {
    let mut discover_command = StreamingCommand::new(resolve_current_binary())
        .arg("game")
        .arg("discover")
        .arg("--menu");
    if let Some(scan_path) = scan_path {
        discover_command = discover_command.arg(scan_path);
    }
    if hide_existing {
        discover_command = discover_command.arg("--hide-existing");
    }
    if no_cache {
        discover_command = discover_command.arg("--no-cache");
    }
    discover_command
}

enum DirectoryScanResult {
    Back,
    Resolved(EmulatorPrefillResult),
}

fn select_from_scanned_directory(
    scan_path: &str,
    context: &GameCreationContext,
    no_cache: bool,
    hide_existing: &mut bool,
) -> Result<DirectoryScanResult> {
    loop {
        let keybinds = add_menu_keybinds(*hide_existing)?;
        let result = FzfWrapper::builder()
            .gamepad_navigation(true)
            .header(
                HeaderBuilder::new(NerdFont::FolderOpen, "Scanned Games")
                    .field(
                        "Added games",
                        if *hide_existing { "hidden" } else { "shown" },
                    )
                    .build(),
            )
            .prompt("Select")
            .responsive_layout()
            .command::<MenuSelectionPayload, _>(build_discover_command(
                Some(scan_path),
                no_cache,
                *hide_existing,
            ))
            .initial_rows(back_menu_row()?)
            .keybinds(&keybinds)
            .select()?;

        match result {
            DialogOutcome::Submitted(selection) => {
                if selection.action.is_some() {
                    *hide_existing = !*hide_existing;
                    continue;
                }

                let Some(row) = selection.items.into_iter().next() else {
                    continue;
                };
                match parse_discovery_selection(row)? {
                    SelectedDiscovery::Back => return Ok(DirectoryScanResult::Back),
                    SelectedDiscovery::DiscoveredGame(payload) => {
                        return Ok(DirectoryScanResult::Resolved(resolve_discovered_selection(
                            payload, context, no_cache,
                        )?));
                    }
                    SelectedDiscovery::ManualEntry | SelectedDiscovery::ScanDirectory => {
                        return Ok(DirectoryScanResult::Back);
                    }
                }
            }
            DialogOutcome::Cancelled => return Ok(DirectoryScanResult::Back),
        }
    }
}

fn prompt_scan_directory() -> Result<Option<String>> {
    let selection = PathInputBuilder::new()
        .header(HeaderBuilder::new(
            NerdFont::FolderOpen,
            "Choose a directory or Wine prefix to scan",
        ))
        .manual_prompt(format!(
            "{} Enter a directory to scan",
            char::from(NerdFont::Edit)
        ))
        .scope(FilePickerScope::Directories)
        .picker_hint(format!(
            "{} Select the directory that contains the game or prefix",
            char::from(NerdFont::Info)
        ))
        .manual_option_label(format!(
            "{} Type a directory path",
            char::from(NerdFont::Edit)
        ))
        .picker_option_label(format!(
            "{} Browse and choose a directory",
            char::from(NerdFont::FolderOpen)
        ))
        .choose()?;

    match selection {
        PathInputSelection::Manual(input) => {
            let trimmed = input.trim();
            if trimmed.is_empty() {
                FzfWrapper::message("Directory path cannot be empty.")?;
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        PathInputSelection::Picker(path) | PathInputSelection::WinePrefix(path) => {
            Ok(Some(path.to_string_lossy().to_string()))
        }
        PathInputSelection::Cancelled => Ok(None),
    }
}

fn resolve_discovered_selection(
    mut payload: MenuSelectionPayload,
    context: &GameCreationContext,
    no_cache: bool,
) -> Result<EmulatorPrefillResult> {
    if payload.existing {
        let tracked_name = payload
            .tracked_name
            .or(payload.display_name)
            .unwrap_or_else(|| "Unknown Game".to_string());

        if context.installation_exists(&tracked_name) {
            Ok(EmulatorPrefillResult::OpenGameMenu(tracked_name))
        } else {
            Ok(EmulatorPrefillResult::SetupTrackedGame {
                game_name: tracked_name,
                discovered_save_path: payload.save_path,
            })
        }
    } else {
        let mut group = None;
        if payload.save_path.is_none()
            && let Some(crate::game::platforms::discovery::DiscoveryLaunchHint::Emulator {
                platform: crate::game::launch_command::EmulatorPlatform::Pcsx2,
                source,
                ..
            }) = &payload.launch_hint
        {
            match select_pcsx2_saves(
                payload.display_name.as_deref().unwrap_or("PS2 game"),
                *source,
                context,
            )? {
                Some(SaveMapping::Card(path)) => payload.save_path = Some(path),
                Some(SaveMapping::Group(id)) => group = Some(id),
                _ => return Ok(EmulatorPrefillResult::Cancelled),
            }
        }
        if let Some(name) = &payload.display_name
            && context.game_exists(name)
        {
            payload.display_name =
                match FzfWrapper::input(&format!("'{name}' is already tracked. Name this game"))? {
                    crate::menu_utils::DialogOutcome::Submitted(name)
                        if !name.trim().is_empty() =>
                    {
                        Some(name.trim().into())
                    }
                    _ => return Ok(EmulatorPrefillResult::Cancelled),
                };
        }
        let launch_command = payload
            .launch_hint
            .as_ref()
            .map(|hint| hint.prefilled_command())
            .transpose()?
            .flatten()
            .map(|command| command.to_string());
        let options = AddGameOptions {
            discovery_launch_hint: payload.launch_hint,
            name: payload.display_name,
            description: None,
            launch_command,
            save_path: payload.save_path,
            create_save_path: false,
            skip_save_setup: false,
            no_cache,
        };
        Ok(match group {
            Some(group) => EmulatorPrefillResult::OpenPrefilledSharedAddEditor { options, group },
            None => EmulatorPrefillResult::OpenPrefilledAddEditor(options),
        })
    }
}

#[derive(Clone)]
enum SaveMapping {
    Card(String),
    Group(String),
    Manual,
}

#[derive(Clone)]
struct SaveMappingItem {
    label: String,
    key: String,
    preview: crate::menu::protocol::FzfPreview,
    mapping: SaveMapping,
}

impl crate::menu_utils::FzfSelectable for SaveMappingItem {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_key(&self) -> String {
        self.key.clone()
    }
    fn fzf_preview(&self) -> crate::menu::protocol::FzfPreview {
        self.preview.clone()
    }
}

fn select_pcsx2_saves(
    game: &str,
    source: crate::game::platforms::discovery::EmulatorSaveSource,
    context: &GameCreationContext,
) -> Result<Option<SaveMapping>> {
    use crate::game::platforms::discovery::{DiscoveredGame, DiscoveryLaunchHint};
    let mut items = Vec::new();
    for group in &context.config.save_groups {
        if let Some(binding) = context
            .installations
            .save_groups
            .iter()
            .find(|binding| binding.id == group.id)
        {
            items.push(SaveMappingItem {
                label: format!("Shared group: {} ({})", group.name, group.id),
                key: format!("group:{}", group.id),
                preview: PreviewBuilder::new()
                    .header(NerdFont::Folder, &group.name)
                    .field("Path", &binding.saves.save_path.display_string())
                    .text("All games in this group share one save history and restore together.")
                    .build(),
                mapping: SaveMapping::Group(group.id.clone()),
            });
        }
    }
    for card in crate::game::platforms::discovery::memcard::discover(
        crate::game::launch_command::EmulatorPlatform::Pcsx2,
    )? {
        if !matches!(card.launch_hint(), Some(DiscoveryLaunchHint::Emulator { source: found, .. }) if found == source)
        {
            continue;
        }
        let Some(path) = card.save_path() else {
            continue;
        };
        let normalized = crate::game::ownership::normalized_path(path)?;
        let already_owned = context
            .config
            .bound_owner_ids(&context.installations)
            .iter()
            .any(|id| {
                context
                    .config
                    .resolve_owner(&context.installations, id)
                    .is_ok_and(|owner| {
                        crate::game::ownership::normalized_path(owner.save_path.as_path())
                            .is_ok_and(|bound| {
                                normalized.starts_with(&bound) || bound.starts_with(&normalized)
                            })
                    })
            });
        if already_owned {
            continue;
        }
        items.push(SaveMappingItem {
            label: format!("Card: {}", card.display_name()),
            key: format!("card:{}", path.display()),
            preview: card.build_preview(),
            mapping: SaveMapping::Card(path.to_string_lossy().into_owned()),
        });
    }
    items.push(SaveMappingItem {
        label: "Choose another save path".into(),
        key: "manual".into(),
        preview: PreviewBuilder::new()
            .header(NerdFont::Folder, "Choose saves")
            .text("Choose an individual file card or folder card.")
            .text("Cards already owned by a game must be assigned to a shared group before reuse.")
            .build(),
        mapping: SaveMapping::Manual,
    });
    match FzfWrapper::builder()
        .gamepad_navigation(true)
        .header(Header::fancy(&format!("Save card for {game}")))
        .items(items)
        .select_one()?
    {
        crate::menu_utils::DialogOutcome::Submitted(item) => match item.mapping {
            SaveMapping::Manual => Ok(super::add::prompt_manual_save_path(game)?
                .map(|path| SaveMapping::Card(path.as_path().to_string_lossy().into_owned()))),
            mapping => Ok(Some(mapping)),
        },
        _ => Ok(None),
    }
}

enum SelectedDiscovery {
    ManualEntry,
    ScanDirectory,
    Back,
    DiscoveredGame(MenuSelectionPayload),
}

fn parse_discovery_selection(
    row: DecodedStreamingMenuItem<MenuSelectionPayload>,
) -> Result<SelectedDiscovery> {
    match row.kind.as_str() {
        "manual" => Ok(SelectedDiscovery::ManualEntry),
        "scan-directory" => Ok(SelectedDiscovery::ScanDirectory),
        "back" => Ok(SelectedDiscovery::Back),
        "discovered" => Ok(SelectedDiscovery::DiscoveredGame(row.payload)),
        other => Err(anyhow!("Unknown discovery selection kind: {}", other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::game::config::{Game, GameInstallation, InstallationsConfig, InstantGameConfig};
    use std::path::PathBuf;

    fn discover_args(hide_existing: bool) -> Vec<String> {
        build_discover_command(None, false, hide_existing)
            .into_command()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn add_menu_binds_the_hide_toggle() {
        let binds = add_menu_keybinds(false).unwrap();
        let toggle = binds
            .iter()
            .find(|bind| bind.keyboard_key().map(MenuKey::as_str) == Some("alt-h"))
            .expect("add menu should bind alt-h");
        assert_eq!(toggle.label, "hide added");
        assert_eq!(toggle.action, ToggleHidden);

        let binds = add_menu_keybinds(true).unwrap();
        let toggle = binds
            .iter()
            .find(|bind| bind.keyboard_key().map(MenuKey::as_str) == Some("alt-h"))
            .expect("add menu should keep alt-h bound when hidden");
        assert_eq!(toggle.label, "show added");
    }

    #[test]
    fn discovery_command_passes_the_hide_filter() {
        let args = discover_args(true);

        assert!(args.iter().any(|arg| arg == "--hide-existing"));
    }

    #[test]
    fn discovery_command_omits_the_hide_filter_by_default() {
        let args = discover_args(false);

        assert!(!args.iter().any(|arg| arg == "--hide-existing"));
    }

    #[test]
    fn parse_manual_selection() {
        let selection = parse_discovery_selection(
            DecodedStreamingMenuItem::<MenuSelectionPayload>::decode(&manual_menu_row().unwrap())
                .unwrap(),
        )
        .unwrap();
        assert!(matches!(selection, SelectedDiscovery::ManualEntry));
    }

    #[test]
    fn parse_scan_directory_selection() {
        let selection = parse_discovery_selection(
            DecodedStreamingMenuItem::<MenuSelectionPayload>::decode(
                &scan_directory_menu_row().unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(matches!(selection, SelectedDiscovery::ScanDirectory));
    }

    #[test]
    fn parse_back_selection() {
        let selection = parse_discovery_selection(
            DecodedStreamingMenuItem::<MenuSelectionPayload>::decode(&back_menu_row().unwrap())
                .unwrap(),
        )
        .unwrap();
        assert!(matches!(selection, SelectedDiscovery::Back));
    }

    #[test]
    fn parse_discovered_selection_payload() {
        let line = StreamingMenuItem::new(
            "discovered",
            "sable",
            "display",
            MenuSelectionPayload {
                existing: false,
                display_name: Some("Sable".to_string()),
                tracked_name: None,
                save_path: Some("/games/Sable".to_string()),
                game_path: None,
                launch_hint: None,
                platform_short: None,
            },
        )
        .preview(crate::menu::protocol::FzfPreview::Text(
            "preview".to_string(),
        ))
        .encode()
        .unwrap();

        match parse_discovery_selection(
            DecodedStreamingMenuItem::<MenuSelectionPayload>::decode(&line).unwrap(),
        )
        .unwrap()
        {
            SelectedDiscovery::DiscoveredGame(parsed) => {
                assert_eq!(parsed.display_name.as_deref(), Some("Sable"));
                assert_eq!(parsed.save_path.as_deref(), Some("/games/Sable"));
            }
            SelectedDiscovery::ManualEntry
            | SelectedDiscovery::ScanDirectory
            | SelectedDiscovery::Back => panic!("expected discovered selection"),
        }
    }

    fn make_context(with_installation: bool) -> GameCreationContext {
        let mut installations = Vec::new();
        if with_installation {
            installations.push(GameInstallation::with_kind(
                "Sable",
                TildePath::new(PathBuf::from("/tmp/save")),
                crate::game::config::PathContentKind::Directory,
            ));
        }

        GameCreationContext {
            config: InstantGameConfig {
                repo: TildePath::new(PathBuf::from("/tmp/repo")),
                repo_password: "instantgamepassword".to_string(),
                games: vec![Game::new("Sable")],
                retention_policy: Default::default(),
                ..Default::default()
            },
            installations: InstallationsConfig {
                installations,
                ..Default::default()
            },
        }
    }

    #[test]
    fn existing_discovered_game_opens_menu_when_installation_exists() {
        let result = resolve_discovered_selection(
            MenuSelectionPayload {
                existing: true,
                display_name: Some("Sable".to_string()),
                tracked_name: Some("Sable".to_string()),
                save_path: Some("/games/Sable".to_string()),
                game_path: None,
                launch_hint: None,
                platform_short: None,
            },
            &make_context(true),
            false,
        )
        .unwrap();

        assert!(matches!(result, EmulatorPrefillResult::OpenGameMenu(name) if name == "Sable"));
    }

    #[test]
    fn existing_discovered_game_without_installation_triggers_setup() {
        let result = resolve_discovered_selection(
            MenuSelectionPayload {
                existing: true,
                display_name: Some("Sable".to_string()),
                tracked_name: Some("Sable".to_string()),
                save_path: Some("/games/Sable".to_string()),
                game_path: None,
                launch_hint: None,
                platform_short: None,
            },
            &make_context(false),
            false,
        )
        .unwrap();

        assert!(matches!(
            result,
            EmulatorPrefillResult::SetupTrackedGame {
                game_name,
                discovered_save_path
            } if game_name == "Sable" && discovered_save_path.as_deref() == Some("/games/Sable")
        ));
    }
}
