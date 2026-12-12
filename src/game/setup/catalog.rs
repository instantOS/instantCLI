use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, bounded};
use sha2::{Digest, Sha256};

use crate::game::config::InstantGameConfig;
use crate::game::games::discover::DiscoveredGameRecord;
use crate::game::launch_command::EmulatorPlatform;
use crate::game::platforms::discovery::DiscoveryLaunchHint;

use super::restic::{SnapshotOverview, refresh_snapshot_overview};

pub(super) type Histories = HashMap<String, SnapshotOverview>;
type LookupResult = std::result::Result<Histories, String>;

pub(super) struct RepositoryLookup {
    pub cached: Option<Histories>,
    pub result: Arc<OnceLock<LookupResult>>,
    pub ready: Receiver<()>,
    pub key: String,
}

impl RepositoryLookup {
    pub fn start(config: &InstantGameConfig) -> Result<Self> {
        let mut digest = Sha256::new();
        digest.update(config.repo.as_path().as_os_str().as_encoded_bytes());
        let key = hex::encode(digest.finalize());
        let path = dirs::cache_dir().map(|directory| {
            directory
                .join("instant")
                .join("game-setup")
                .join(format!("{key}.json"))
        });
        let cached = path.as_ref().and_then(|path| read_index(path).ok());
        let result = Arc::new(OnceLock::new());
        let (finished, ready) = bounded(0);
        let config = config.clone();
        let output = result.clone();
        std::thread::Builder::new()
            .name("game-backup-index".into())
            .spawn(move || {
                let observation =
                    refresh_snapshot_overview(&config).map_err(|error| format!("{error:#}"));
                if let (Ok(index), Some(path)) = (&observation, path)
                    && let Err(error) = write_index(path, index)
                {
                    log::debug!(target: "game-setup", "Could not cache the backup index: {error:#}");
                }
                let _ = output.set(observation);
                drop(finished);
            })
            .context("Failed to start repository lookup")?;
        Ok(Self {
            cached,
            result,
            ready,
            key,
        })
    }

    pub fn wait(&self) -> Result<&LookupResult> {
        if self.result.get().is_none() {
            println!("Checking the repository for existing backups…");
            let _ = self.ready.recv();
        }
        self.result.get().context("Repository lookup stopped")
    }
}

fn read_index(path: &PathBuf) -> Result<Histories> {
    let file = std::fs::File::open(path)?;
    anyhow::ensure!(
        file.metadata()?.len() <= 8 * 1024 * 1024,
        "Backup index exceeds its size limit"
    );
    Ok(serde_json::from_reader(BufReader::new(file))?)
}

fn write_index(path: PathBuf, index: &Histories) -> Result<()> {
    const INDEX_MAX_BYTES: usize = 8 * 1024 * 1024;
    let directory = path.parent().context("Missing backup index directory")?;
    std::fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    {
        use std::io::Write;
        let mut writer = BufWriter::new(temporary.as_file_mut());
        serde_json::to_writer(&mut writer, index)?;
        writer.flush()?;
    }
    if temporary.as_file().metadata()?.len() as usize > INDEX_MAX_BYTES {
        // An oversized index is not loaded on the next start; avoid replacing
        // a usable older one with a file that would be discarded anyway.
        return Ok(());
    }
    temporary.persist(path)?;
    Ok(())
}

pub(super) fn steam_id(local: &DiscoveredGameRecord) -> Option<u32> {
    match local.launch_hint {
        Some(DiscoveryLaunchHint::Steam { app_id })
            if crate::game::restic::tags::is_steam_store_app(app_id) =>
        {
            Some(app_id)
        }
        _ => None,
    }
}

pub(super) fn discovery_key(local: &DiscoveredGameRecord) -> String {
    if let Some(id) = steam_id(local) {
        return format!("steam:{id}");
    }
    if matches!(
        local.launch_hint,
        Some(DiscoveryLaunchHint::Emulator {
            platform: EmulatorPlatform::Azahar,
            ..
        })
    ) {
        // Earlier Azahar links could have been confirmed under a guessed
        // game's name. Require confirmation against the current discovery.
        return format!("local:v2:{}", local.unique_key);
    }
    format!("local:{}", local.unique_key)
}

pub(super) fn title_words(title: &str) -> Vec<String> {
    let mut words: Vec<_> = title
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.len() > 1 && words[0] == "the" {
        words.remove(0);
    }
    words
}

pub(super) fn titles_match(left: &[String], right: &[String]) -> bool {
    if left.is_empty() || right.is_empty() {
        return false;
    }
    left == right
        || left.len().min(right.len()) >= 2
            && (left.starts_with(right) || right.starts_with(left))
            && left
                .iter()
                .filter(|word| word.chars().all(|c| c.is_ascii_digit()))
                .eq(right
                    .iter()
                    .filter(|word| word.chars().all(|c| c.is_ascii_digit())))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Evidence {
    Title,
    Steam,
    Linked,
}

pub(super) fn evidence(
    words: &[String],
    app_id: Option<u32>,
    linked: Option<&str>,
    history_name: &str,
    history_words: &[String],
    history: &SnapshotOverview,
) -> Option<Evidence> {
    if linked == Some(history_name) {
        Some(Evidence::Linked)
    } else if let Some(id) = app_id.filter(|_| !history.steam_ids.is_empty()) {
        history
            .steam_ids
            .contains(&id)
            .then_some(if history.steam_ids.len() == 1 {
                Evidence::Steam
            } else {
                Evidence::Title
            })
    } else {
        titles_match(words, history_words).then_some(Evidence::Title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_subtitles_without_matching_a_different_numbered_game() {
        let title = title_words("Witcher 3");
        assert!(titles_match(
            &title,
            &title_words("The Witcher 3: Wild Hunt")
        ));
        assert!(titles_match(
            &title,
            &title_words("Witcher 3 – Complete Edition")
        ));
        assert!(!titles_match(&title, &title_words("Witcher 2")));
        assert!(!titles_match(
            &title_words("Final Fantasy"),
            &title_words("Final Fantasy 7")
        ));
    }
}
