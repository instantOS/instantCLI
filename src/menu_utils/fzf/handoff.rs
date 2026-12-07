use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::common::shell::shell_quote;

use super::builder::FzfBuilder;
use super::types::MenuKey;

/// Carry a multi-select session across a nested dialog, using stable row IDs
/// to restore the cursor and marks after the list is reordered.
pub(crate) struct SelectionHandoff {
    directory: tempfile::TempDir,
}

pub(crate) struct SelectionState {
    query: String,
    focused: String,
    marked: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct SelectionHandoffConfig {
    directory: PathBuf,
    key: MenuKey,
    restore: Option<Restore>,
}

#[derive(Debug, Clone)]
pub(super) struct Restore {
    directory: PathBuf,
    focused: String,
    marked: Vec<String>,
    positions: HashMap<String, Option<usize>>,
    row_count: usize,
}

impl SelectionHandoff {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            directory: tempfile::Builder::new()
                .prefix("ins-pick-")
                .tempdir_in("/tmp")?,
        })
    }

    pub(crate) fn configure(
        &self,
        mut builder: FzfBuilder,
        key: &MenuKey,
        state: Option<&SelectionState>,
    ) -> Result<FzfBuilder> {
        let directory = self.directory.path();
        match fs::remove_file(directory.join("state")) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Failed to clear saved menu selection"),
        }
        let restore = if let Some(state) = state {
            if state.focused.is_empty() && state.marked.is_empty() {
                builder = builder.query(&state.query);
                None
            } else {
                fs::write(directory.join("query"), &state.query)?;
                // If preparing positions fails, exit instead of opening a
                // picker with stale marks from an earlier invocation.
                fs::write(directory.join("actions"), "abort")?;
                let mut positions = HashMap::from([(state.focused.clone(), None)]);
                positions.extend(state.marked.iter().map(|key| (key.clone(), None)));
                Some(Restore {
                    directory: directory.to_owned(),
                    focused: state.focused.clone(),
                    marked: state.marked.clone(),
                    positions,
                    row_count: 0,
                })
            }
        } else {
            None
        };
        builder.shared.handoff = Some(SelectionHandoffConfig {
            directory: directory.to_owned(),
            key: key.clone(),
            restore,
        });
        Ok(builder)
    }

    pub(crate) fn saved_state(&self) -> Result<Option<SelectionState>> {
        let contents = match fs::read_to_string(self.directory.path().join("state")) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("Failed to read saved menu selection"),
        };
        let mut fields = contents.splitn(3, '\0');
        let query = fields.next().unwrap_or_default().to_owned();
        let focused = fields
            .next()
            .context("Saved selection is missing its focus")?
            .to_owned();
        let marked = fields
            .next()
            .context("Saved selection is missing its marked rows")?;
        Ok(Some(SelectionState {
            query,
            focused,
            marked: marked.lines().map(str::to_owned).collect(),
        }))
    }
}

impl SelectionHandoffConfig {
    /// Abort the renderer after writing the state. The action has its own
    /// output because fzf's regular multi-select output falls back to focus
    /// when there are no marks, and omits focus when there are marks.
    pub(super) fn configure(&self, command: &mut Command, key_field: usize) -> Option<&Restore> {
        let state = quoted_path(&self.directory.join("state"));
        command.arg("--bind").arg(format!(
            "{}:execute-silent(printf '%s\\000' {{q}} {{{key_field}}} > {state}; \
             if [ \"$FZF_SELECT_COUNT\" -gt 0 ]; then cat {{+f{key_field}}} >> {state}; fi)+abort",
            self.key.as_str(),
        ));
        if let Some(restore) = &self.restore {
            let actions = quoted_path(&restore.directory.join("actions"));
            command
                .arg("--sync")
                .arg("--bind")
                .arg(format!("load:transform:cat -- {actions}"));
        }
        self.restore.as_ref()
    }
}

impl Restore {
    pub(super) fn record_row(&mut self, key: &str) {
        self.row_count += 1;
        if let Some(position) = self.positions.get_mut(key) {
            *position = Some(self.row_count);
        }
    }

    pub(super) fn prepare(self) -> Result<()> {
        // Select against the unfiltered list first, including marks hidden by
        // the saved query. Tracking then follows focus as filtering resumes.
        let mut actions = String::from("unbind(load)+");
        for position in self.marked.iter().filter_map(|key| self.positions[key]) {
            actions.push_str(&format!("pos({position})+select+"));
        }
        if let Some(position) = self.positions[&self.focused] {
            actions.push_str(&format!("pos({position})+track-current+"));
        } else {
            actions.push_str("first+");
        }
        let query = quoted_path(&self.directory.join("query"));
        actions.push_str(&format!("transform-query:cat -- {query}"));
        let mut file = tempfile::NamedTempFile::new_in(&self.directory)?;
        file.write_all(actions.as_bytes())?;
        file.persist(self.directory.join("actions"))
            .context("Failed to publish menu selection to restore")?;
        Ok(())
    }
}

fn quoted_path(path: &Path) -> String {
    shell_quote(&path.to_string_lossy())
}
