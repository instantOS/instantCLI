use anyhow::Result;

use crate::game::launch_command::EmulatorPlatform;
use crate::game::platforms::discovery::{
    DiscoveredGame, DiscoveryLaunchHint, EmulatorSaveSource, memcard,
};
use crate::menu_utils::{
    DialogOutcome, FilePickerScope, FzfSelectable, FzfWrapper, HeaderBuilder, PathInputBuilder,
    PathInputSelection,
};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::{FzfPreview, PreviewBuilder};

use super::add::AddGameOptions;
use super::discover::DiscoveredGameRecord;
use super::manager::GameCreationContext;

pub(crate) fn prompt_scan_directory() -> Result<Option<String>> {
    let selection = PathInputBuilder::new()
        .header(HeaderBuilder::new(
            NerdFont::FolderOpen,
            "Choose a directory or Wine prefix to scan",
        ))
        .manual_prompt("Enter a directory to scan")
        .scope(FilePickerScope::Directories)
        .picker_hint("Select the directory that contains the game or prefix")
        .choose()?;
    Ok(match selection {
        PathInputSelection::Manual(input) if !input.trim().is_empty() => Some(input.trim().into()),
        PathInputSelection::Manual(_) => {
            FzfWrapper::message("Directory path cannot be empty.")?;
            None
        }
        PathInputSelection::Picker(path) | PathInputSelection::WinePrefix(path) => {
            Some(path.to_string_lossy().into_owned())
        }
        PathInputSelection::Cancelled => None,
    })
}

pub(super) fn prepare_discovered_add(
    mut game: DiscoveredGameRecord,
    context: &GameCreationContext,
    no_cache: bool,
) -> Result<Option<(AddGameOptions, Option<String>)>> {
    let mut group = None;
    if game.save_path.is_none()
        && let Some(DiscoveryLaunchHint::Emulator {
            platform: EmulatorPlatform::Pcsx2,
            source,
            ..
        }) = &game.launch_hint
    {
        match select_pcsx2_saves(&game.name, *source, context)? {
            Some(SaveMapping::Card(path)) => game.save_path = Some(path),
            Some(SaveMapping::Group(id)) => group = Some(id),
            _ => return Ok(None),
        }
    }
    if context.game_exists(&game.name) {
        let DialogOutcome::Submitted(name) = FzfWrapper::input(&format!(
            "'{}' is already tracked. Name this game",
            game.name
        ))?
        else {
            return Ok(None);
        };
        if name.trim().is_empty() {
            return Ok(None);
        }
        game.name = name.trim().into();
    }
    let launch_command = game
        .launch_hint
        .as_ref()
        .map(DiscoveryLaunchHint::prefilled_command)
        .transpose()?
        .flatten()
        .map(|command| command.to_string());
    Ok(Some((
        AddGameOptions {
            discovery_launch_hint: game.launch_hint,
            name: Some(game.name),
            launch_command,
            save_path: game.save_path,
            no_cache,
            ..Default::default()
        },
        group,
    )))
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
    preview: FzfPreview,
    mapping: SaveMapping,
}

impl FzfSelectable for SaveMappingItem {
    fn fzf_display_text(&self) -> String {
        self.label.clone()
    }
    fn fzf_preview(&self) -> FzfPreview {
        self.preview.clone()
    }
}

fn select_pcsx2_saves(
    game: &str,
    source: EmulatorSaveSource,
    context: &GameCreationContext,
) -> Result<Option<SaveMapping>> {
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
                preview: PreviewBuilder::new()
                    .header(NerdFont::Folder, &group.name)
                    .field("Path", &binding.saves.save_path.display_string())
                    .text("All games in this group share one save history and restore together.")
                    .build(),
                mapping: SaveMapping::Group(group.id.clone()),
            });
        }
    }
    for card in memcard::discover(EmulatorPlatform::Pcsx2)? {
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
        if !already_owned {
            items.push(SaveMappingItem {
                label: format!("Card: {}", card.display_name()),
                preview: card.build_preview(),
                mapping: SaveMapping::Card(path.to_string_lossy().into_owned()),
            });
        }
    }
    items.push(SaveMappingItem {
        label: "Choose another save path".into(),
        preview: PreviewBuilder::new()
            .header(NerdFont::Folder, "Choose saves")
            .text("Choose an individual file card or folder card.")
            .text("Cards already owned by a game must be assigned to a shared group before reuse.")
            .build(),
        mapping: SaveMapping::Manual,
    });
    match FzfWrapper::builder()
        .gamepad_navigation(true)
        .header(HeaderBuilder::new(NerdFont::Folder, format!("Save card for {game}")).build())
        .responsive_layout()
        .items(items)
        .select_one()?
    {
        DialogOutcome::Submitted(item) => match item.mapping {
            SaveMapping::Manual => Ok(super::add::prompt_manual_save_path(game)?
                .map(|path| SaveMapping::Card(path.as_path().to_string_lossy().into_owned()))),
            mapping => Ok(Some(mapping)),
        },
        DialogOutcome::Cancelled => Ok(None),
    }
}
