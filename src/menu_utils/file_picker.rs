use anyhow::{Context, Result, anyhow};
use dirs::cache_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::{Builder as TempFileBuilder, NamedTempFile};
use which::which;

use super::fzf::{DialogOutcome, FzfWrapper};
use crate::menu_utils::YaziController;
use crate::menu_utils::process::tracked_spawn;

const YAZI_INIT_LUA: &str = include_str!("yazi_init.lua");
const YAZI_CACHE_SUBDIR: &str = "ins/menu/yazi";

fn yazi_config_dir() -> PathBuf {
    // Honor $TMPDIR via std::env::temp_dir() so platforms like Termux
    // (which use $PREFIX/tmp instead of /tmp) get a writable fallback.
    let mut base = cache_dir().unwrap_or_else(std::env::temp_dir);
    for segment in YAZI_CACHE_SUBDIR.split('/') {
        base.push(segment);
    }
    base
}

fn ensure_yazi_config(show_hidden: bool) -> Result<PathBuf> {
    let dir = yazi_config_dir();
    fs::create_dir_all(&dir).with_context(|| {
        format!(
            "Failed to create Yazi config directory at {}",
            dir.display()
        )
    })?;

    let init_path = dir.join("init.lua");
    write_if_changed(&init_path, YAZI_INIT_LUA)?;

    let config_path = dir.join("yazi.toml");
    let config_content = format!(
        "[mgr]\nshow_hidden = {}\nsort_by = \"natural\"\n",
        if show_hidden { "true" } else { "false" }
    );
    write_if_changed(&config_path, &config_content)?;

    Ok(dir)
}

fn write_if_changed(path: &Path, contents: &str) -> Result<()> {
    let should_write = match fs::read_to_string(path) {
        Ok(existing) => existing != contents,
        Err(_) => true,
    };

    if should_write {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to prepare directory for {}", parent.display()))?;
        }

        fs::write(path, contents).with_context(|| format!("Failed to write {}", path.display()))?;
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum FilePickerScope {
    #[default]
    Files,
    Directories,
    FilesAndDirectories,
}

impl FilePickerScope {
    pub fn as_env_value(&self) -> &'static str {
        match self {
            FilePickerScope::Files => "files",
            FilePickerScope::Directories => "directories",
            FilePickerScope::FilesAndDirectories => "both",
        }
    }
}

pub struct FilePickerBuilder {
    start_dir: Option<PathBuf>,
    start_path: Option<PathBuf>,
    scope: FilePickerScope,
    multi: bool,
    custom_hint: Option<String>,
    show_hidden: bool,
}

impl FilePickerBuilder {
    pub fn new() -> Self {
        Self {
            start_dir: None,
            start_path: None,
            scope: FilePickerScope::Files,
            multi: false,
            custom_hint: None,
            show_hidden: false,
        }
    }

    pub fn start_dir<P: Into<PathBuf>>(mut self, dir: P) -> Self {
        self.start_dir = Some(dir.into());
        self
    }

    pub fn start_path<P: Into<PathBuf>>(mut self, path: P) -> Self {
        self.start_path = Some(path.into());
        self
    }

    pub fn scope(mut self, scope: FilePickerScope) -> Self {
        self.scope = scope;
        self
    }

    pub fn multi(mut self, multi: bool) -> Self {
        self.multi = multi;
        self
    }

    pub fn hint<S: Into<String>>(mut self, hint: S) -> Self {
        self.custom_hint = Some(hint.into());
        self
    }

    pub fn show_hidden(mut self, show: bool) -> Self {
        self.show_hidden = show;
        self
    }

    /// Pick paths with yazi.
    ///
    /// Returns the submitted selections; when [`FilePickerBuilder::multi`] is
    /// disabled only the first selection is kept, matching the advertised
    /// single-pick hint. Cancellation is [`DialogOutcome::Cancelled`];
    /// failures are returned through the outer `Result`.
    pub fn pick(self) -> Result<DialogOutcome<Vec<PathBuf>>> {
        #[cfg(test)]
        if let Some(resp) = crate::menu_utils::mock::pop_mock() {
            use crate::menu_utils::mock::MockResponse;
            let outcome = match resp {
                MockResponse::FilePickerSelected(path) => {
                    DialogOutcome::Submitted(vec![PathBuf::from(path)])
                }
                MockResponse::FilePickerMultiSelected(paths) => {
                    DialogOutcome::Submitted(paths.into_iter().map(PathBuf::from).collect())
                }
                MockResponse::FilePickerCancelled => DialogOutcome::Cancelled,
                other => panic!("Mock: expected file picker response, got {other:?}"),
            };
            return Ok(Self::finalize_selection_by(&self.multi, outcome));
        }
        let multi = self.multi;
        self.run_yazi()
            .map(|outcome| Self::finalize_selection_by(&multi, outcome))
    }

    /// Pick exactly one path. Extra selections — possible when the chooser file
    /// was edited manually — are normalized to the first entry.
    pub fn pick_one(self) -> Result<DialogOutcome<PathBuf>> {
        match self.pick()? {
            DialogOutcome::Submitted(mut paths) => {
                if paths.is_empty() {
                    anyhow::bail!("file picker returned an empty selection");
                }
                Ok(DialogOutcome::Submitted(paths.remove(0)))
            }
            DialogOutcome::Cancelled => Ok(DialogOutcome::Cancelled),
        }
    }

    fn run_yazi(self) -> Result<DialogOutcome<Vec<PathBuf>>> {
        let yazi_path = Self::resolve_yazi_path()?;
        let config_dir = ensure_yazi_config(self.show_hidden)?;
        self.pick_with_yazi(&yazi_path, &config_dir)
    }

    fn resolve_yazi_path() -> Result<PathBuf> {
        crate::common::package::expose_dependency_commands(&[
            &crate::settings::deps::YAZI,
            &crate::settings::deps::YAZI_CLI,
        ])?;
        which("yazi")
            .context("`yazi` command was not found. Install it to use the menu file picker.")
    }

    fn pick_with_yazi(
        &self,
        yazi_path: &Path,
        config_dir: &Path,
    ) -> Result<DialogOutcome<Vec<PathBuf>>> {
        let mut preselect: Option<PathBuf> = None;

        loop {
            let chooser_file = Self::create_chooser_file()?;
            let chooser_path = chooser_file.path().to_path_buf();

            let status =
                self.launch_yazi(yazi_path, config_dir, &chooser_path, preselect.as_deref())?;

            if !status.success() {
                return Ok(DialogOutcome::Cancelled);
            }

            let selections = Self::read_selections(&chooser_path);
            drop(chooser_file);

            if selections.is_empty() {
                return Ok(DialogOutcome::Cancelled);
            }

            let (selections, invalid_entries) = self.filter_by_scope(selections);

            if let Some(next_preselect) = self.handle_invalid_entries(&invalid_entries)? {
                preselect = Some(next_preselect);
                continue;
            }

            if selections.is_empty() {
                if !invalid_entries.is_empty() {
                    let requested = self.selection_kind();
                    return Err(anyhow!(
                        "No {} selected. Ensure you press Enter on a valid {}.",
                        requested,
                        requested
                    ));
                }
                return Ok(DialogOutcome::Cancelled);
            }

            return Ok(DialogOutcome::Submitted(selections));
        }
    }

    fn create_chooser_file() -> Result<NamedTempFile> {
        TempFileBuilder::new()
            .prefix("ins-menu-picker-")
            .suffix(".txt")
            .tempfile()
            .context("Failed to create temporary chooser file")
    }

    fn read_selections(chooser_path: &Path) -> Vec<PathBuf> {
        fs::read_to_string(chooser_path)
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect()
    }

    fn filter_by_scope(&self, selections: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut valid = Vec::new();
        let mut invalid = Vec::new();

        for path in selections {
            match self.scope {
                FilePickerScope::Files => {
                    if path.is_file() {
                        valid.push(path);
                    } else {
                        invalid.push(path);
                    }
                }
                FilePickerScope::Directories => {
                    if path.is_dir() {
                        valid.push(path);
                    } else {
                        invalid.push(path);
                    }
                }
                FilePickerScope::FilesAndDirectories => valid.push(path),
            }
        }

        (valid, invalid)
    }

    fn handle_invalid_entries(&self, invalid_entries: &[PathBuf]) -> Result<Option<PathBuf>> {
        if invalid_entries.is_empty() {
            return Ok(None);
        }

        let first_invalid = invalid_entries.first().unwrap();
        match self.scope {
            FilePickerScope::Files => {
                if !first_invalid.is_dir() {
                    return Ok(None);
                }

                let message = format!(
                    "`{}` is a directory.\n\nPlease choose a file instead.",
                    first_invalid.display()
                );
                FzfWrapper::message(&message)?;
            }
            FilePickerScope::Directories => {
                if !first_invalid.is_file() {
                    return Ok(None);
                }

                let message = format!(
                    "`{}` is a file.\n\nPlease choose a directory instead.",
                    first_invalid.display()
                );
                FzfWrapper::message(&message)?;
            }
            FilePickerScope::FilesAndDirectories => return Ok(None),
        }

        Ok(invalid_entries.first().cloned())
    }

    fn selection_kind(&self) -> &'static str {
        match self.scope {
            FilePickerScope::Files => "file",
            FilePickerScope::Directories => "directory",
            FilePickerScope::FilesAndDirectories => "entry",
        }
    }

    /// Normalize a yazi selection: canonicalize submitted paths and, in
    /// single-pick mode, keep only the first entry.
    fn finalize_selection_by(
        multi: &bool,
        outcome: DialogOutcome<Vec<PathBuf>>,
    ) -> DialogOutcome<Vec<PathBuf>> {
        let DialogOutcome::Submitted(mut selections) = outcome else {
            return DialogOutcome::Cancelled;
        };

        for path in &mut selections {
            if let Ok(canonical) = fs::canonicalize(path.as_path()) {
                *path = canonical;
            }
        }

        // Single-pick mode advertised "Enter: choose": keep only the first
        // selection, discarding anything added via manual chooser edits.
        if !multi {
            selections.truncate(1);
        }
        DialogOutcome::Submitted(selections)
    }

    fn launch_yazi(
        &self,
        yazi_path: &Path,
        config_dir: &Path,
        chooser_path: &Path,
        initial_selection: Option<&Path>,
    ) -> Result<std::process::ExitStatus> {
        let controller = YaziController::prepare(yazi_path, self.multi)?;
        let mut cmd = Command::new(yazi_path);
        cmd.arg("--chooser-file")
            .arg(chooser_path)
            .env("YAZI_CONFIG_HOME", config_dir)
            .env("INS_MENU_PICKER_MULTI", if self.multi { "1" } else { "0" })
            .env("INS_MENU_PICKER_SCOPE", self.scope.as_env_value());

        if let Some(controller) = &controller {
            controller.add_client_id(&mut cmd);
            cmd.env("INS_MENU_PICKER_GAMEPAD_HINT", controller.picker_hint());
        }

        if let Some(ref hint) = self.custom_hint {
            cmd.env("INS_MENU_PICKER_HINT", hint);
        }

        let mut current_dir = self.start_dir.clone();

        if let Some(selection) = initial_selection
            && current_dir.is_none()
        {
            current_dir = selection
                .is_dir()
                .then(|| selection.to_path_buf())
                .or_else(|| selection.parent().map(|parent| parent.to_path_buf()));
        }

        let launch_target = if let Some(selection) = initial_selection {
            Some(selection.to_path_buf())
        } else if let Some(path) = &self.start_path {
            Some(path.clone())
        } else {
            self.start_dir.clone()
        };

        if current_dir.is_none()
            && let Some(path) = &self.start_path
        {
            current_dir = path
                .is_dir()
                .then(|| path.clone())
                .or_else(|| path.parent().map(|parent| parent.to_path_buf()));
        }

        // Only pass a launch target if it actually exists on disk; otherwise
        // yazi may refuse to start (especially on platforms like Termux where
        // hardcoded Linux paths from configs do not exist).
        let launch_target = launch_target.filter(|p| p.exists());

        // Drop `current_dir` if the path does not exist or is not a directory.
        // On Termux/Android, a stale path can cause `spawn()` to fail with
        // ENOENT, which surfaces as a generic "Failed to launch Yazi file
        // picker" error. Fall back to the process's existing cwd in that case.
        let current_dir = current_dir.and_then(|p| {
            if p.is_dir() {
                Some(p)
            } else {
                p.parent()
                    .filter(|parent| parent.is_dir())
                    .map(|parent| parent.to_path_buf())
            }
        });

        if let Some(target) = &launch_target {
            cmd.arg(target);
        }

        if let Some(dir) = &current_dir {
            cmd.current_dir(dir);
        }

        cmd.stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());

        let tracked = tracked_spawn(&mut cmd).with_context(|| {
            format!(
                "Failed to launch Yazi file picker (binary: {}, cwd: {})",
                yazi_path.display(),
                current_dir
                    .as_deref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_else(|| "<inherited>".to_string())
            )
        })?;

        let _controller_reader = controller.as_ref().and_then(YaziController::attach);
        let status = tracked.wait().context("Failed to wait for Yazi process")?;

        Ok(status)
    }
}

#[cfg(test)]
mod mock_tests {
    use super::*;
    use crate::menu_utils::MockQueue;

    #[test]
    fn test_mock_file_picker_returns_canned_path() {
        let _guard = MockQueue::new().file_picker("/home/user/.bashrc").guard();
        let result = FilePickerBuilder::new().pick().unwrap();
        assert_eq!(
            result,
            crate::menu_utils::DialogOutcome::Submitted(vec![PathBuf::from("/home/user/.bashrc")])
        );
    }

    #[test]
    fn test_mock_file_picker_pick_one() {
        let _guard = MockQueue::new().file_picker("/home/user/docs").guard();
        let result = FilePickerBuilder::new().pick_one().unwrap();
        assert_eq!(
            result,
            crate::menu_utils::DialogOutcome::Submitted(PathBuf::from("/home/user/docs"))
        );
    }

    #[test]
    fn test_mock_file_picker_multi() {
        let _guard = MockQueue::new()
            .file_picker_multi(vec!["/a.txt".into(), "/b.txt".into()])
            .guard();
        let result = FilePickerBuilder::new().multi(true).pick().unwrap();
        assert_eq!(
            result,
            crate::menu_utils::DialogOutcome::Submitted(vec![
                PathBuf::from("/a.txt"),
                PathBuf::from("/b.txt")
            ])
        );
    }

    /// Single-pick mode keeps only the first of a multi payload, matching the
    /// advertised single-choice hint.
    #[test]
    fn test_mock_file_picker_single_mode_truncates_multi_selection() {
        let _guard = MockQueue::new()
            .file_picker_multi(vec!["/a.txt".into(), "/b.txt".into()])
            .guard();
        let result = FilePickerBuilder::new().pick().unwrap();
        assert_eq!(
            result,
            crate::menu_utils::DialogOutcome::Submitted(vec![PathBuf::from("/a.txt")])
        );
    }

    #[test]
    fn test_mock_file_picker_cancelled() {
        let _guard = MockQueue::new().file_picker_cancelled().guard();
        let result = FilePickerBuilder::new().pick().unwrap();
        assert_eq!(result, crate::menu_utils::DialogOutcome::Cancelled);
    }

    #[test]
    fn test_mock_file_picker_pick_one_cancelled() {
        let _guard = MockQueue::new().file_picker_cancelled().guard();
        let result = FilePickerBuilder::new().pick_one().unwrap();
        assert_eq!(result, crate::menu_utils::DialogOutcome::Cancelled);
    }

    #[test]
    fn files_scope_invalid_directory_reopens_picker_at_directory() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("games");
        std::fs::create_dir(&directory).unwrap();

        let _guard = MockQueue::new().message_ack().guard();
        let builder = FilePickerBuilder::new().scope(FilePickerScope::Files);

        let preselect = builder
            .handle_invalid_entries(std::slice::from_ref(&directory))
            .unwrap();

        assert_eq!(preselect, Some(directory));
    }

    #[test]
    fn directories_scope_invalid_file_reopens_picker_at_file() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("Game.exe");
        std::fs::write(&file, b"").unwrap();

        let _guard = MockQueue::new().message_ack().guard();
        let builder = FilePickerBuilder::new().scope(FilePickerScope::Directories);

        let preselect = builder
            .handle_invalid_entries(std::slice::from_ref(&file))
            .unwrap();

        assert_eq!(preselect, Some(file));
    }
}
