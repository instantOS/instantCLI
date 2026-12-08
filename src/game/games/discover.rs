use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use serde::{Deserialize, Serialize};
use serde_json::json;
use walkdir::WalkDir;

use crate::game::platforms::discovery::{
    self as platform_discovery, DiscoveredGame, DiscoveryEvent, DiscoverySource,
};
use crate::game::platforms::ludusavi::choose_primary_save;
use crate::menu_utils::StreamingMenuItem;
use crate::preview::GameSavePreviewPayload;
use crate::ui::catppuccin::{colors, format_icon_colored, format_with_color};
use crate::ui::nerd_font::NerdFont;
use crate::ui::prelude::{Level, OutputFormat, emit, get_output_format};
use crate::ui::preview::FzfPreview;

use super::manager::GameCreationContext;

const DISCOVERY_CACHE_VERSION: u32 = 5;
const DISCOVERY_CACHE_FILE: &str = "game-discovery-cache.json";
const DISCOVERY_CACHE_MAX_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveredGameRecord {
    pub name: String,
    pub platform: String,
    pub platform_short: String,
    pub unique_key: String,
    pub save_path: Option<String>,
    pub game_path: Option<String>,
    pub launch_hint: Option<crate::game::platforms::discovery::DiscoveryLaunchHint>,
    pub prefix_path: Option<String>,
    pub existing: bool,
    pub tracked_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuSelectionPayload {
    pub existing: bool,
    pub display_name: Option<String>,
    pub tracked_name: Option<String>,
    pub save_path: Option<String>,
    pub game_path: Option<String>,
    pub launch_hint: Option<crate::game::platforms::discovery::DiscoveryLaunchHint>,
    pub platform_short: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedDiscoveredGame {
    record: DiscoveredGameRecord,
    preview_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiscoveryCacheFile {
    version: u32,
    entries: Vec<CachedDiscoveredGame>,
}

pub fn list_discovered_games(
    sources: &[DiscoverySource],
    scan_path: Option<&str>,
    use_cache: bool,
) -> Result<()> {
    match get_output_format() {
        OutputFormat::Json => emit_discovered_games_as_json(sources, scan_path, use_cache),
        OutputFormat::Text => emit_discovered_games_as_text(sources, scan_path, use_cache),
    }
}

pub fn print_streaming_menu_rows(
    sources: &[DiscoverySource],
    scan_path: Option<&str>,
    use_cache: bool,
    hide_existing: bool,
) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout());

    stream_discovered_records(
        sources,
        scan_path,
        use_cache,
        |_, _, _| Ok(()),
        |game| {
            if hide_existing && game.record.existing {
                return Ok(());
            }
            write_discovered_menu_row(&mut out, &game)
        },
    )
}

pub(crate) fn stream_setup_games(
    scan_path: Option<&str>,
    use_cache: bool,
    mut found: impl FnMut(DiscoveredGameRecord) -> Result<()>,
) -> Result<()> {
    use platform_discovery::DiscoveryLaunchHint;
    let mut steam_with_saves = HashSet::new();
    stream_discovered_records(
        &[],
        scan_path,
        use_cache,
        |_, _, _| Ok(()),
        |game| {
            if let Some(DiscoveryLaunchHint::Steam { app_id }) = game.record.launch_hint {
                steam_with_saves.insert(app_id);
            }
            found(game.record)
        },
    )?;
    if scan_path.is_some() {
        return Ok(());
    }
    let context = GameCreationContext::load()?;
    for (app_id, name) in platform_discovery::steam::installed_steam_titles()? {
        if steam_with_saves.contains(&app_id) {
            continue;
        }
        let hint = DiscoveryLaunchHint::Steam { app_id };
        let tracked_name = find_existing_discovery(&name, None, None, Some(&hint), &context);
        found(DiscoveredGameRecord {
            name,
            platform: "Steam".into(),
            platform_short: "Steam".into(),
            unique_key: format!("steam:{app_id}"),
            save_path: None,
            game_path: None,
            launch_hint: Some(hint),
            prefix_path: None,
            existing: tracked_name.is_some(),
            tracked_name,
        })?;
    }
    Ok(())
}

fn write_discovered_menu_row(out: &mut impl Write, game: &DiscoveredGameWithPreview) -> Result<()> {
    writeln!(
        out,
        "{}",
        StreamingMenuItem::new(
            "discovered",
            game.record.unique_key.clone(),
            discovered_menu_display(
                game.record
                    .tracked_name
                    .as_deref()
                    .unwrap_or(game.record.name.as_str()),
                &game.record.platform_short,
                game.record.existing,
            ),
            MenuSelectionPayload {
                existing: game.record.existing,
                display_name: Some(game.record.name.clone()),
                tracked_name: game.record.tracked_name.clone(),
                save_path: game.record.save_path.clone(),
                game_path: game.record.game_path.clone(),
                launch_hint: game.record.launch_hint.clone(),
                platform_short: Some(game.record.platform_short.clone()),
            },
        )
        .preview(discovered_menu_preview(&game.record))
        .encode()?
    )?;
    out.flush()?;
    Ok(())
}

fn load_discovered_games_with_preview(
    sources: &[DiscoverySource],
    scan_path: Option<&str>,
    use_cache: bool,
) -> Result<Vec<DiscoveredGameWithPreview>> {
    let mut records = Vec::new();
    stream_discovered_records(
        sources,
        scan_path,
        use_cache,
        |_, _, _| Ok(()),
        |game| {
            records.push(game);
            Ok(())
        },
    )?;

    records.sort_by(|a, b| {
        a.record
            .name
            .to_lowercase()
            .cmp(&b.record.name.to_lowercase())
    });

    Ok(records)
}

fn emit_discovered_games_as_json(
    sources: &[DiscoverySource],
    scan_path: Option<&str>,
    use_cache: bool,
) -> Result<()> {
    let discovered = load_discovered_games_with_preview(sources, scan_path, use_cache)?;
    let games_json: Vec<&DiscoveredGameRecord> =
        discovered.iter().map(|game| &game.record).collect();

    emit(
        Level::Info,
        "game.discover",
        if discovered.is_empty() {
            "No discoverable games found."
        } else {
            "Discovered games."
        },
        Some(json!({
            "count": discovered.len(),
            "games": games_json,
        })),
    );

    Ok(())
}

fn emit_discovered_games_as_text(
    sources: &[DiscoverySource],
    scan_path: Option<&str>,
    use_cache: bool,
) -> Result<()> {
    let progress = create_discovery_progress(platform_discovery::active_sources(sources).len());
    let mut count = 0usize;

    stream_discovered_records(
        sources,
        scan_path,
        use_cache,
        |index, total, message| {
            progress.set_length(total.max(1) as u64);
            progress.set_position(index as u64);
            progress.set_message(message.to_string());
            Ok(())
        },
        |game| {
            count += 1;
            progress.println(render_discovered_game(&game.record));
            Ok(())
        },
    )?;

    progress.finish_and_clear();
    if count == 0 {
        emit(
            Level::Info,
            "game.discover",
            "No discoverable games found.",
            Some(json!({ "count": 0, "games": [] })),
        );
    } else {
        emit(
            Level::Info,
            "game.discover",
            &format!(
                "Discovered {count} game{}.",
                if count == 1 { "" } else { "s" }
            ),
            Some(json!({ "count": count })),
        );
    }

    Ok(())
}

fn create_discovery_progress(source_count: usize) -> ProgressBar {
    let total = source_count.max(1) as u64;
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} {msg}")
            .unwrap()
            .tick_chars("-\\|/")
            .progress_chars("#>-"),
    );
    pb.set_message("Preparing discovery");
    pb.enable_steady_tick(std::time::Duration::from_millis(100));
    pb
}

fn render_discovered_game(game: &DiscoveredGameRecord) -> String {
    let mut text = format!(
        "- {} ({})\n  Save path: {}\n",
        game.name,
        game.platform,
        game.save_path
            .as_deref()
            .unwrap_or("Choose a save card or group when adding")
    );
    if let Some(game_path) = &game.game_path {
        text.push_str(&format!("  Game path: {}\n", game_path));
    }
    if let Some(prefix_path) = &game.prefix_path {
        text.push_str(&format!("  Prefix path: {}\n", prefix_path));
    }
    if let Some(tracked_name) = &game.tracked_name {
        text.push_str(&format!("  Tracked as: {}\n", tracked_name));
    } else {
        text.push_str(&format!(
            "  Add with: ins game add --name {}{}\n",
            shell_quote(&game.name),
            game.save_path
                .as_deref()
                .map(|path| format!(" --save-path {}", shell_quote(path)))
                .unwrap_or_default()
        ));
    }
    text
}

fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }

    format!("'{}'", value.replace('\'', "'\\''"))
}

fn stream_discovered_records<F, G>(
    sources: &[DiscoverySource],
    scan_path: Option<&str>,
    use_cache: bool,
    mut on_progress: F,
    mut on_game: G,
) -> Result<()>
where
    F: FnMut(usize, usize, &str) -> Result<()>,
    G: FnMut(DiscoveredGameWithPreview) -> Result<()>,
{
    let context = GameCreationContext::load().ok();
    let mut seen_game_keys = HashSet::new();
    let result_root = scan_path
        .map(expand_scan_path)
        .transpose()?
        .map(PathBuf::from);
    // Keep cache entries in file order: `HashMap` iteration used to randomize
    // the first rows of the menu between runs.
    let mut cache_entries = if use_cache {
        load_valid_cached_entries()?
    } else {
        Vec::new()
    };

    if use_cache {
        for cached in cache_entries.clone() {
            let runtime_game = cached_into_runtime_game(cached, context.as_ref());
            if cached_record_matches_request(&runtime_game.record, sources, result_root.as_deref())
                && seen_game_keys.insert(runtime_game.record.unique_key.clone())
            {
                on_game(runtime_game)?;
            }
        }
    }

    let mut emit_game = |game: DiscoveredGameWithPreview| {
        if seen_game_keys.insert(game.record.unique_key.clone()) {
            cache_entries.push(CachedDiscoveredGame {
                record: game.record.clone(),
                preview_text: game.preview_text.clone(),
            });
            on_game(game)?;
        }
        Ok(())
    };

    if let Some(scan_path) = scan_path {
        let root = result_root
            .clone()
            .unwrap_or_else(|| PathBuf::from(scan_path));
        if let Some(prefix) = find_prefix_root(&root) {
            on_progress(0, 1, &format!("Scanning Wine prefix {}", prefix.display()))?;
            let install_hint_root = if root == prefix {
                None
            } else {
                Some(root.as_path())
            };
            let result = stream_generic_prefix_records(
                &prefix,
                Some(&root),
                install_hint_root,
                install_hint_root.is_some(),
                context.as_ref(),
                emit_game,
            );
            if use_cache {
                save_discovery_cache(cache_entries)?;
            }
            return result;
        }

        let nested_prefixes = find_prefixes_under_root(&root);
        if !nested_prefixes.is_empty() {
            let total = nested_prefixes.len();
            for (index, prefix) in nested_prefixes.into_iter().enumerate() {
                on_progress(
                    index,
                    total,
                    &format!("Scanning Wine prefix {}", prefix.display()),
                )?;
                stream_generic_prefix_records(
                    &prefix,
                    Some(&root),
                    None,
                    false,
                    context.as_ref(),
                    &mut emit_game,
                )?;
            }

            if use_cache {
                save_discovery_cache(cache_entries)?;
            }
            return Ok(());
        }

        on_progress(0, 1, &format!("Scanning {}", root.display()))?;
        let mut known_prefixes = Vec::new();

        let result = platform_discovery::discover_selected_events(sources, |event| match event {
            DiscoveryEvent::SourceStarted { .. } => Ok(()),
            DiscoveryEvent::GameFound(game) => {
                let record = into_record_with_preview(game, context.as_ref());
                if record_is_under_root(&record.record, &root) {
                    if let Some(prefix_path) = record_prefix_path(&record.record) {
                        known_prefixes.push(prefix_path);
                    }
                    emit_game(record)?;
                }
                Ok(())
            }
        });
        result?;

        for prefix in find_prefixes_under_root(&root) {
            if known_prefixes.iter().any(|known| known == &prefix) {
                continue;
            }
            stream_generic_prefix_records(
                &prefix,
                Some(&root),
                None,
                false,
                context.as_ref(),
                &mut emit_game,
            )?;
        }

        if use_cache {
            save_discovery_cache(cache_entries)?;
        }
        return Ok(());
    }

    let result = platform_discovery::discover_selected_events(sources, |event| match event {
        DiscoveryEvent::SourceStarted {
            index,
            total,
            label,
            ..
        } => on_progress(index, total, label),
        DiscoveryEvent::GameFound(game) => {
            emit_game(into_record_with_preview(game, context.as_ref()))
        }
    });

    result?;
    if use_cache {
        save_discovery_cache(cache_entries)?;
    }
    Ok(())
}

fn expand_scan_path(scan_path: &str) -> Result<String> {
    shellexpand::full(scan_path)
        .map_err(|e| anyhow::anyhow!("Failed to expand path '{}': {}", scan_path, e))
        .and_then(|value| {
            let expanded = value.into_owned();
            let path = PathBuf::from(&expanded);
            let absolute = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()?.join(path)
            };
            let normalized = std::fs::canonicalize(&absolute).unwrap_or(absolute);
            Ok(normalized.to_string_lossy().to_string())
        })
}

fn find_prefix_root(path: &Path) -> Option<PathBuf> {
    let mut current = path.to_path_buf();

    loop {
        if current.join("drive_c").is_dir() {
            return Some(current);
        }

        if !current.pop() {
            break;
        }
    }

    None
}

fn stream_generic_prefix_records<F>(
    prefix: &Path,
    result_root: Option<&Path>,
    install_hint_root: Option<&Path>,
    focus_manifest_entries: bool,
    context: Option<&GameCreationContext>,
    mut on_game: F,
) -> Result<()>
where
    F: FnMut(DiscoveredGameWithPreview) -> Result<()>,
{
    let mut options = match install_hint_root {
        Some(root) => crate::game::platforms::ludusavi::WinePrefixScanOptions::new(prefix)
            .with_install_hint_root(root),
        None => crate::game::platforms::ludusavi::WinePrefixScanOptions::new(prefix),
    };
    options.focus_manifest_entries = focus_manifest_entries;

    crate::game::platforms::ludusavi::stream_wine_prefix_saves(options, |game_saves| {
        let save = match choose_primary_save(game_saves) {
            Some(s) => s,
            None => return Ok(()),
        };
        let display_name = if save.game_name.trim().is_empty() {
            "Unknown Wine Game".to_string()
        } else {
            save.game_name
        };
        let save_path = PathBuf::from(save.save_path);
        let existing_name =
            context.and_then(|ctx| find_existing_game(&display_name, save_path.as_path(), ctx));

        let mut game = crate::game::platforms::discovery::prefix::PrefixDiscoveredGame::new(
            crate::game::platforms::discovery::prefix::PrefixSource::Wine,
            display_name,
            prefix.to_path_buf(),
            save_path,
        );

        if let Some(existing_name) = existing_name {
            game.set_existing(existing_name);
        }

        let discovered = into_record_with_preview(Box::new(game), context);
        if result_root.is_none_or(|root| record_is_under_root(&discovered.record, root)) {
            on_game(discovered)?;
        }
        Ok(())
    })?;

    Ok(())
}

fn record_is_under_root(record: &DiscoveredGameRecord, root: &Path) -> bool {
    record_prefix_path(record).is_some_and(|path| path.starts_with(root))
        || record
            .save_path
            .as_deref()
            .is_some_and(|path| Path::new(path).starts_with(root))
        || record
            .game_path
            .as_deref()
            .is_some_and(|path| Path::new(path).starts_with(root))
}

fn record_prefix_path(record: &DiscoveredGameRecord) -> Option<PathBuf> {
    record
        .prefix_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|path| path.join("drive_c").is_dir())
}

fn into_record_with_preview(
    mut game: Box<dyn DiscoveredGame>,
    context: Option<&GameCreationContext>,
) -> DiscoveredGameWithPreview {
    if let Some(existing_name) = context.and_then(|ctx| {
        find_existing_discovery(
            game.display_name(),
            game.save_path().map(|p| p.as_path()),
            game.game_path().map(|p| p.as_path()),
            game.launch_hint().as_ref(),
            ctx,
        )
    }) {
        game.set_existing(existing_name);
    }

    DiscoveredGameWithPreview {
        preview_text: preview_to_text(game.build_preview()),
        record: DiscoveredGameRecord {
            launch_hint: game.launch_hint(),
            name: game.display_name().to_string(),
            platform: game.platform_name().to_string(),
            platform_short: game.platform_short().to_string(),
            unique_key: game.unique_key(),
            save_path: game
                .save_path()
                .map(|path| path.to_string_lossy().to_string()),
            game_path: game
                .game_path()
                .map(|path| path.to_string_lossy().to_string()),
            prefix_path: game
                .prefix_path()
                .map(|path| path.to_string_lossy().to_string()),
            existing: game.is_existing(),
            tracked_name: game.tracked_name().map(ToOwned::to_owned),
        },
    }
}

fn cached_into_runtime_game(
    mut cached: CachedDiscoveredGame,
    context: Option<&GameCreationContext>,
) -> DiscoveredGameWithPreview {
    cached.record.existing = false;
    cached.record.tracked_name = None;

    if let Some(existing_name) = context.and_then(|ctx| {
        find_existing_discovery(
            &cached.record.name,
            cached.record.save_path.as_deref().map(Path::new),
            cached.record.game_path.as_deref().map(Path::new),
            cached.record.launch_hint.as_ref(),
            ctx,
        )
    }) {
        cached.record.existing = true;
        cached.record.tracked_name = Some(existing_name);
    }

    DiscoveredGameWithPreview {
        record: cached.record,
        preview_text: cached.preview_text,
    }
}

fn discovery_cache_path() -> Result<PathBuf> {
    let mut path = dirs::cache_dir().context("Unable to resolve cache directory")?;
    path.push("instant");
    fs::create_dir_all(&path).context("Failed to create discovery cache directory")?;
    Ok(path.join(DISCOVERY_CACHE_FILE))
}

fn clear_discovery_cache_path(path: &Path) {
    let _ = fs::remove_file(path);
}

fn read_cache_file(path: &Path) -> Result<Option<DiscoveryCacheFile>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).context("Failed to stat discovery cache"),
    };

    if metadata.len() > DISCOVERY_CACHE_MAX_BYTES {
        clear_discovery_cache_path(path);
        return Ok(None);
    }

    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).context("Failed to read discovery cache"),
    };

    let cache = match serde_json::from_slice::<DiscoveryCacheFile>(&bytes) {
        Ok(cache) if cache.version == DISCOVERY_CACHE_VERSION => cache,
        Ok(_) | Err(_) => {
            clear_discovery_cache_path(path);
            return Ok(None);
        }
    };

    Ok(Some(cache))
}

fn save_discovery_cache(entries: Vec<CachedDiscoveredGame>) -> Result<()> {
    // ROM-only sources already read their emulator cache. Recheck configured
    // paths every time rather than resurrecting removed roots or exclusions.
    let entries = entries
        .into_iter()
        .filter(|entry| entry.record.save_path.is_some());
    // A cached record may be re-emitted by a live scan under the same key.
    // Keep the last (freshest) copy while preserving the file order.
    let mut seen_keys = HashSet::new();
    let mut entries: Vec<_> = entries
        .rev()
        .filter(|entry| seen_keys.insert(entry.record.unique_key.clone()))
        .collect();
    entries.reverse();
    let path = discovery_cache_path()?;
    let cache = DiscoveryCacheFile {
        version: DISCOVERY_CACHE_VERSION,
        entries,
    };
    let bytes = serde_json::to_vec(&cache).context("Failed to serialize discovery cache")?;

    if bytes.len() as u64 > DISCOVERY_CACHE_MAX_BYTES {
        clear_discovery_cache_path(&path);
        return Ok(());
    }

    fs::write(&path, bytes).context("Failed to write discovery cache")?;
    Ok(())
}

fn is_cached_record_valid(record: &DiscoveredGameRecord) -> bool {
    if record
        .save_path
        .as_deref()
        .is_some_and(|path| !Path::new(path).exists())
    {
        return false;
    }

    if record.save_path.is_none() && record.game_path.is_none() {
        return false;
    }
    record
        .game_path
        .as_deref()
        .is_none_or(|path| Path::new(path).exists())
        && record
            .prefix_path
            .as_deref()
            .is_none_or(|path| Path::new(path).exists())
}

fn load_valid_cached_entries() -> Result<Vec<CachedDiscoveredGame>> {
    let path = discovery_cache_path()?;
    let Some(cache) = read_cache_file(&path)? else {
        return Ok(Vec::new());
    };

    let mut valid_entries = Vec::new();
    let mut seen_keys = HashSet::new();
    let mut changed = false;

    for entry in cache.entries {
        if !is_cached_record_valid(&entry.record) {
            changed = true;
            continue;
        }
        if !seen_keys.insert(entry.record.unique_key.clone()) {
            changed = true;
            continue;
        }
        valid_entries.push(entry);
    }

    if changed {
        save_discovery_cache(valid_entries.clone())?;
    }

    Ok(valid_entries)
}

fn cached_record_matches_request(
    record: &DiscoveredGameRecord,
    sources: &[DiscoverySource],
    result_root: Option<&Path>,
) -> bool {
    if !sources.is_empty() {
        let source_matches = sources
            .iter()
            .copied()
            .any(|source| record_matches_source(record, source));
        if !source_matches {
            return false;
        }
    }

    result_root.is_none_or(|root| record_is_under_root(record, root))
}

fn record_matches_source(record: &DiscoveredGameRecord, source: DiscoverySource) -> bool {
    match source {
        DiscoverySource::Switch => record.platform_short == "Switch",
        DiscoverySource::Lichii => record.platform_short == "Lichii",
        DiscoverySource::Ps2 => record.platform_short == "PS2",
        DiscoverySource::Ps1 => record.platform_short == "PS1",
        DiscoverySource::ThreeDs => record.platform_short == "3DS",
        DiscoverySource::Epic => record.platform_short == "Epic",
        DiscoverySource::Steam => record.platform_short == "Steam",
        DiscoverySource::Faugus => record.platform_short == "Faugus",
        DiscoverySource::Wine => record.platform_short == "Wine",
    }
}

fn find_prefixes_under_root(root: &Path) -> Vec<PathBuf> {
    let mut prefixes = Vec::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_dir())
    {
        let path = entry.path();
        if path.join("drive_c").is_dir() {
            prefixes.push(path.to_path_buf());
        }
    }

    prefixes.sort();
    prefixes.dedup();
    prefixes
}

fn find_existing_discovery(
    name: &str,
    save_path: Option<&Path>,
    game_path: Option<&Path>,
    hint: Option<&crate::game::platforms::discovery::DiscoveryLaunchHint>,
    context: &GameCreationContext,
) -> Option<String> {
    if let Some(crate::game::platforms::discovery::DiscoveryLaunchHint::Steam { app_id }) = hint {
        for game in &context.config.games {
            let command = context
                .installations
                .installations
                .iter()
                .find(|entry| entry.game_name == game.name)
                .and_then(|entry| entry.launch_command.as_ref())
                .or(game.launch_command.as_ref());
            if let Some(crate::game::launch_command::LaunchCommand {
                kind: crate::game::launch_command::LaunchCommandKind::Steam(steam),
                ..
            }) = command
                && steam.app_id == *app_id
            {
                return Some(game.name.0.clone());
            }
        }
    }
    if let Some(path) = game_path {
        let wanted = crate::game::ownership::normalized_path(path).ok()?;
        for game in &context.config.games {
            let command = context
                .installations
                .installations
                .iter()
                .find(|entry| entry.game_name == game.name)
                .and_then(|entry| entry.launch_command.as_ref())
                .or(game.launch_command.as_ref());
            if let Some(crate::game::launch_command::LaunchCommand {
                kind: crate::game::launch_command::LaunchCommandKind::Emulator(emulator),
                ..
            }) = command
                && crate::game::ownership::normalized_path(&emulator.game)
                    .is_ok_and(|path| path == wanted)
                && match hint {
                    Some(crate::game::platforms::discovery::DiscoveryLaunchHint::Emulator {
                        platform,
                        source,
                        ..
                    }) => *platform == emulator.platform && source.matches(&emulator.launcher),
                    _ => true,
                }
            {
                return Some(game.name.0.clone());
            }
        }
    }
    if game_path.is_some() && save_path.is_none() {
        return None;
    }
    match save_path {
        Some(path) => find_existing_game(name, path, context),
        None => context
            .config
            .games
            .iter()
            .find(|game| game.name.0 == name)
            .map(|game| game.name.0.clone()),
    }
}

fn find_existing_game(
    discovered_name: &str,
    save_path: &std::path::Path,
    context: &GameCreationContext,
) -> Option<String> {
    find_existing_game_for_save(save_path, context).or_else(|| {
        context
            .config
            .games
            .iter()
            .find(|game| game.name.0 == discovered_name)
            .map(|game| game.name.0.clone())
    })
}

fn find_existing_game_for_save(
    save_path: &std::path::Path,
    context: &GameCreationContext,
) -> Option<String> {
    context
        .installations
        .installations
        .iter()
        .find(|inst| {
            inst.saves
                .as_ref()
                .is_some_and(|saves| saves.save_path.as_path() == save_path)
        })
        .map(|inst| inst.game_name.0.clone())
        .or_else(|| {
            context
                .installations
                .save_groups
                .iter()
                .find_map(|binding| {
                    if binding.saves.save_path.as_path() != save_path {
                        return None;
                    }
                    context
                        .config
                        .games
                        .iter()
                        .find(|game| game.save_group.as_deref() == Some(binding.id.as_str()))
                        .map(|game| game.name.0.clone())
                })
        })
}

fn discovered_menu_display(display_name: &str, platform_short: &str, existing: bool) -> String {
    let icon = if existing {
        format_icon_colored(NerdFont::Gamepad, colors::GREEN)
    } else {
        match platform_short {
            "Switch" => format_icon_colored(NerdFont::Gamepad, colors::GREEN),
            "PS2" | "PS1" => format_icon_colored(NerdFont::Disc, colors::SAPPHIRE),
            "3DS" => format_icon_colored(NerdFont::Gamepad, colors::YELLOW),
            "Epic" => format_icon_colored(NerdFont::Windows, colors::BLUE),
            "Steam" => format_icon_colored(NerdFont::Steam, colors::SAPPHIRE),
            _ => format_icon_colored(NerdFont::Gamepad, colors::GREEN),
        }
    };

    if existing {
        let added = format_with_color("[added]", colors::GREEN);
        return format!(
            "{icon} {} ({platform_short}) {added}",
            format_with_color(display_name, colors::GREEN)
        );
    }

    format!("{icon} {display_name} ({platform_short})")
}

fn preview_to_text(preview: FzfPreview) -> String {
    match preview {
        FzfPreview::Text(text) => text,
        FzfPreview::Command(command) => command,
        FzfPreview::None => String::new(),
    }
}

fn discovered_menu_preview(record: &DiscoveredGameRecord) -> FzfPreview {
    FzfPreview::Command(
        GameSavePreviewPayload {
            name: record.name.clone(),
            platform: record.platform.clone(),
            platform_short: record.platform_short.clone(),
            save_path: record.save_path.clone(),
            game_path: record.game_path.clone(),
            prefix_path: record.prefix_path.clone(),
            existing: record.existing,
            tracked_name: record.tracked_name.clone(),
        }
        .preview_command(),
    )
}

#[derive(Clone)]
struct DiscoveredGameWithPreview {
    record: DiscoveredGameRecord,
    preview_text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::TildePath;
    use crate::game::config::{Game, GameInstallation, InstallationsConfig, InstantGameConfig};
    use crate::menu_utils::StreamingMenuItem;
    use std::path::PathBuf;

    #[test]
    fn added_games_are_green_and_badged() {
        let added = discovered_menu_display("Sable", "Epic", true);
        let new = discovered_menu_display("Sable", "Epic", false);

        assert!(added.contains("[added]"));
        assert!(added.contains(&format_with_color("Sable", colors::GREEN)));
        assert!(!new.contains("[added]"));
        assert!(!new.contains(&format_with_color("Sable", colors::GREEN)));
    }

    #[test]
    fn menu_fields_are_sanitized() {
        let row = StreamingMenuItem::new("a\tb\nc\rd\0e", "key", "display", serde_json::json!({}))
            .encode()
            .unwrap();
        assert!(row.starts_with("a b c d e\t"));
    }

    #[test]
    fn menu_row_encodes_payload() {
        let row = StreamingMenuItem::new(
            "manual",
            "manual",
            "display",
            MenuSelectionPayload {
                existing: false,
                display_name: Some("Game".to_string()),
                tracked_name: None,
                save_path: Some("/tmp/save".to_string()),
                game_path: None,
                launch_hint: None,
                platform_short: None,
            },
        )
        .preview(FzfPreview::Text("preview".to_string()))
        .encode()
        .unwrap();

        let fields: Vec<&str> = row.split('\t').collect();
        assert_eq!(fields.len(), 6);
    }

    #[test]
    fn find_prefix_root_walks_up_to_drive_c() {
        let prefix = tempfile::tempdir().unwrap();
        let nested = prefix
            .path()
            .join("drive_c")
            .join("users")
            .join("steamuser")
            .join("AppData");
        std::fs::create_dir_all(&nested).unwrap();

        let resolved = find_prefix_root(&nested).unwrap();
        assert_eq!(resolved, prefix.path());
    }

    #[test]
    fn expand_scan_path_makes_relative_paths_absolute() {
        let original_dir = std::env::current_dir().unwrap();
        let temp = tempfile::tempdir().unwrap();
        std::env::set_current_dir(temp.path()).unwrap();

        let expanded = expand_scan_path(".").unwrap();

        std::env::set_current_dir(original_dir).unwrap();
        assert_eq!(
            expanded,
            std::fs::canonicalize(temp.path())
                .unwrap()
                .to_string_lossy()
                .to_string()
        );
    }

    #[test]
    fn invalid_cache_file_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game-discovery-cache.json");
        std::fs::write(&path, b"{not json").unwrap();

        let loaded = read_cache_file(&path).unwrap();

        assert!(loaded.is_none());
        assert!(!path.exists());
    }

    #[test]
    fn stale_cached_record_is_invalid() {
        let record = DiscoveredGameRecord {
            name: "Game".to_string(),
            platform: "Wine".to_string(),
            platform_short: "Wine".to_string(),
            unique_key: "wine:test".to_string(),
            save_path: Some("/definitely/missing".to_string()),
            game_path: None,
            launch_hint: None,
            prefix_path: None,
            existing: false,
            tracked_name: None,
        };

        assert!(!is_cached_record_valid(&record));
    }

    #[test]
    fn cached_record_respects_source_filter() {
        let record = DiscoveredGameRecord {
            name: "Sable".to_string(),
            platform: "Epic Games".to_string(),
            platform_short: "Epic".to_string(),
            unique_key: "epic:test".to_string(),
            save_path: Some("/tmp/save".to_string()),
            game_path: None,
            launch_hint: None,
            prefix_path: None,
            existing: false,
            tracked_name: None,
        };

        assert!(cached_record_matches_request(
            &record,
            &[DiscoverySource::Epic],
            None
        ));
        assert!(!cached_record_matches_request(
            &record,
            &[DiscoverySource::Steam],
            None
        ));
    }

    #[test]
    fn render_discovered_game_uses_prefix_path_label() {
        let record = DiscoveredGameRecord {
            name: "Under the Waves".to_string(),
            platform: "Wine Prefix".to_string(),
            platform_short: "Wine".to_string(),
            unique_key: "wine:test".to_string(),
            save_path: Some("/tmp/save".to_string()),
            game_path: None,
            launch_hint: None,
            prefix_path: Some("/tmp/prefix".to_string()),
            existing: false,
            tracked_name: None,
        };

        let rendered = render_discovered_game(&record);

        assert!(rendered.contains("Save path: /tmp/save"));
        assert!(rendered.contains("Prefix path: /tmp/prefix"));
        assert!(
            rendered.contains(
                "Add with: ins game add --name 'Under the Waves' --save-path '/tmp/save'"
            )
        );
        assert!(!rendered.contains("Game path:"));
    }

    #[test]
    fn render_discovered_game_omits_add_hint_for_tracked_game() {
        let record = DiscoveredGameRecord {
            name: "Under the Waves".to_string(),
            platform: "Wine Prefix".to_string(),
            platform_short: "Wine".to_string(),
            unique_key: "wine:test".to_string(),
            save_path: Some("/tmp/save".to_string()),
            game_path: None,
            launch_hint: None,
            prefix_path: Some("/tmp/prefix".to_string()),
            existing: true,
            tracked_name: Some("Under the Waves".to_string()),
        };

        let rendered = render_discovered_game(&record);

        assert!(rendered.contains("Tracked as: Under the Waves"));
        assert!(!rendered.contains("Add with:"));
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("Bob's Game"), "'Bob'\\''s Game'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn record_prefix_path_prefers_prefix_field() {
        let temp = tempfile::tempdir().unwrap();
        let prefix = temp.path().join("prefix");
        std::fs::create_dir_all(prefix.join("drive_c")).unwrap();
        let install = temp.path().join("install");

        let record = DiscoveredGameRecord {
            name: "Game".to_string(),
            platform: "Wine Prefix".to_string(),
            platform_short: "Wine".to_string(),
            unique_key: "wine:test".to_string(),
            save_path: Some("/tmp/save".to_string()),
            game_path: Some(install.to_string_lossy().to_string()),
            launch_hint: None,
            prefix_path: Some(prefix.to_string_lossy().to_string()),
            existing: false,
            tracked_name: None,
        };

        let resolved = record_prefix_path(&record);

        assert_eq!(resolved, Some(prefix));
    }

    #[test]
    fn existing_shared_card_opens_a_member_without_a_private_binding() {
        use crate::game::config::{OwnedSaves, PathContentKind, SaveGroupBinding, SharedSaveGroup};
        let mut game = Game::new("Shared game");
        game.save_group = Some("card".into());
        let context = GameCreationContext {
            config: InstantGameConfig {
                games: vec![game],
                save_groups: vec![SharedSaveGroup {
                    id: "card".into(),
                    name: "Card".into(),
                }],
                ..Default::default()
            },
            installations: InstallationsConfig {
                save_groups: vec![SaveGroupBinding {
                    id: "card".into(),
                    saves: OwnedSaves::new(
                        TildePath::new(PathBuf::from("/tmp/shared.ps2")),
                        PathContentKind::File,
                    ),
                }],
                ..Default::default()
            },
        };
        assert_eq!(
            find_existing_game_for_save(Path::new("/tmp/shared.ps2"), &context).as_deref(),
            Some("Shared game")
        );
        assert!(find_existing_game_for_save(Path::new("/tmp/private.ps2"), &context).is_none());
    }

    #[test]
    fn image_identity_finds_renamed_game_and_keeps_save_namespaces_separate() {
        use crate::game::launch_command::{EmulatorPlatform, LaunchCommand};
        use crate::game::platforms::discovery::{DiscoveryLaunchHint, EmulatorSaveSource};
        let mut tracked = Game::new("Renamed game");
        tracked.launch_command = Some(LaunchCommand::from_shell_or_manual(
            "pcsx2-qt -- '/games/title.iso'",
        ));
        let context = GameCreationContext {
            config: InstantGameConfig {
                games: vec![tracked],
                ..Default::default()
            },
            installations: InstallationsConfig::default(),
        };
        let native = DiscoveryLaunchHint::Emulator {
            platform: EmulatorPlatform::Pcsx2,
            source: EmulatorSaveSource::Native,
            game: Some("/games/title.iso".into()),
        };
        let flatpak = DiscoveryLaunchHint::Emulator {
            platform: EmulatorPlatform::Pcsx2,
            source: EmulatorSaveSource::Flatpak,
            game: Some("/games/title.iso".into()),
        };
        assert_eq!(
            find_existing_discovery(
                "Database title",
                None,
                Some(Path::new("/games/title.iso")),
                Some(&native),
                &context
            )
            .as_deref(),
            Some("Renamed game")
        );
        assert!(
            find_existing_discovery(
                "Renamed game",
                None,
                Some(Path::new("/games/title.iso")),
                Some(&flatpak),
                &context
            )
            .is_none()
        );
        assert!(
            find_existing_discovery(
                "Renamed game",
                None,
                Some(Path::new("/games/another.iso")),
                Some(&native),
                &context
            )
            .is_none()
        );
    }

    #[test]
    fn steam_app_id_finds_a_renamed_game_without_a_save_path() {
        use crate::game::launch_command::LaunchCommand;
        use crate::game::platforms::discovery::DiscoveryLaunchHint;
        let mut tracked = Game::new("The Witcher 3: Wild Hunt");
        tracked.launch_command = Some(LaunchCommand::from_shell_or_manual(
            "steam steam://rungameid/292030",
        ));
        let context = GameCreationContext {
            config: InstantGameConfig {
                games: vec![tracked],
                ..Default::default()
            },
            installations: InstallationsConfig::default(),
        };
        let hint = DiscoveryLaunchHint::Steam { app_id: 292030 };
        assert_eq!(
            find_existing_discovery("Witcher 3", None, None, Some(&hint), &context).as_deref(),
            Some("The Witcher 3: Wild Hunt")
        );
        let other = DiscoveryLaunchHint::Steam { app_id: 1 };
        assert!(find_existing_discovery("Witcher 3", None, None, Some(&other), &context).is_none());
    }

    #[test]
    fn existing_game_detection_falls_back_to_name_match() {
        let context = GameCreationContext {
            config: InstantGameConfig {
                repo: TildePath::new(PathBuf::from("/tmp/repo")),
                repo_password: "instantgamepassword".to_string(),
                games: vec![Game::new("STALKER Shadow of Chornobyl  (7.41 GB)")],
                retention_policy: Default::default(),
                ..Default::default()
            },
            installations: InstallationsConfig {
                installations: vec![GameInstallation::with_kind(
                    "Different Game",
                    TildePath::new(PathBuf::from("/tmp/other-save")),
                    crate::game::config::PathContentKind::Directory,
                )],
                ..Default::default()
            },
        };

        let existing = find_existing_game(
            "STALKER Shadow of Chornobyl  (7.41 GB)",
            Path::new("/tmp/discovered-save"),
            &context,
        );

        assert_eq!(
            existing.as_deref(),
            Some("STALKER Shadow of Chornobyl  (7.41 GB)")
        );
    }
}
