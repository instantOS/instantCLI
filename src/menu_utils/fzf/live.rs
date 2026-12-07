//! A choice source whose producer can replace the rows of an open fzf menu.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Read, Seek, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded, select_biased};

use super::builder::FzfBuilder;
use super::preview::PreviewStrategy;
use super::types::{DialogOutcome, FzfSelectable, InitialCursor, MenuKeybind, MenuSelection};
use super::utils::base_fzf_command;
use super::wrapper::{
    configure_menu_args, configure_preview_and_input, configure_separator_mode,
    configure_wrapper_tail, finish_menu_child, format_mixed_row, resolve_fzf_output,
    spawn_menu_child_with_stderr, write_menu_input,
};
use crate::common::shell::shell_quote;

/// A choice with an explicit identity that survives label and preview changes.
pub struct ChoiceRow<T> {
    id: String,
    item: Arc<T>,
}

impl<T> ChoiceRow<T> {
    pub fn new(id: impl Into<String>, item: T) -> Self {
        Self {
            id: id.into(),
            item: Arc::new(item),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn item(&self) -> &T {
        &self.item
    }
}

impl<T> Clone for ChoiceRow<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            item: self.item.clone(),
        }
    }
}

/// The ordered rows and optional single-line status of one choice menu.
pub struct ChoiceFrame<T> {
    pub rows: Vec<ChoiceRow<T>>,
    pub status: Option<String>,
}

impl<T> Clone for ChoiceFrame<T> {
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            status: self.status.clone(),
        }
    }
}

impl<T> ChoiceFrame<T> {
    pub fn new(rows: Vec<ChoiceRow<T>>) -> Self {
        Self { rows, status: None }
    }

    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        self.status = Some(status.into());
        self
    }

    /// Replace an existing row in place. Insertions and removals can be made
    /// directly in `rows` as part of the same edit.
    pub fn update_row(&mut self, id: &str, item: T) -> Result<()> {
        let row = self
            .rows
            .iter_mut()
            .find(|row| row.id == id)
            .with_context(|| format!("No choice row with ID {id:?}"))?;
        row.item = Arc::new(item);
        Ok(())
    }
}

impl<T: FzfSelectable> ChoiceFrame<T> {
    /// Use the items' stable, unique keys as their live row IDs.
    pub fn from_items(items: impl IntoIterator<Item = T>) -> Self {
        Self::new(
            items
                .into_iter()
                .map(|item| ChoiceRow::new(item.fzf_key(), item))
                .collect(),
        )
    }
}

/// Publish changes from a producer while the choice is open. The renderer may
/// skip intermediate frames. Publication does not wait for a repaint.
#[derive(Clone)]
pub struct ChoiceUpdates<T> {
    frame: Arc<Mutex<Arc<ChoiceFrame<T>>>>,
    changed: Sender<()>,
    separator_mode: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("The choice menu has closed")]
struct ChoiceClosed;

impl<T: FzfSelectable> ChoiceUpdates<T> {
    /// Replace the rows, their order, and the status in one operation.
    pub fn replace(&self, frame: ChoiceFrame<T>) -> Result<()> {
        validate_frame(&frame, self.separator_mode)?;
        let mut current = self
            .frame
            .lock()
            .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?;
        self.publish(&mut current, frame)
    }

    /// Publish only if the rows, their order, or the status changed. Reuse
    /// unchanged payloads so the renderer keeps one version of each.
    pub fn replace_if_changed(&self, mut frame: ChoiceFrame<T>) -> Result<bool>
    where
        T: PartialEq,
    {
        let mut current = self
            .frame
            .lock()
            .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?;
        if current.status == frame.status
            && current.rows.len() == frame.rows.len()
            && current
                .rows
                .iter()
                .zip(&frame.rows)
                .all(|(old, new)| old.id == new.id && old.item == new.item)
        {
            return Ok(false);
        }

        validate_frame(&frame, self.separator_mode)?;
        let previous: HashMap<_, _> = current.rows.iter().map(|row| (row.id(), row)).collect();
        for row in &mut frame.rows {
            if let Some(old) = previous.get(row.id())
                && old.item == row.item
            {
                row.item = old.item.clone();
            }
        }
        self.publish(&mut current, frame)?;
        Ok(true)
    }

    /// Run a producer alongside selection. Its cancellation channel
    /// disconnects when selection returns, before the worker is joined.
    pub fn with_producer<R>(
        self,
        producer: impl FnOnce(Self, Receiver<()>) -> Result<()> + Send,
        select: impl FnOnce() -> R,
    ) -> R
    where
        T: Send + Sync,
    {
        thread::scope(|scope| {
            let (close, dismissed) = bounded(0);
            scope.spawn(move || {
                if let Err(error) = producer(self, dismissed)
                    && !error.is::<ChoiceClosed>()
                {
                    log::warn!("Live menu producer stopped: {error:#}");
                }
            });
            let result = select();
            drop(close);
            result
        })
    }

    /// Refresh at the given interval while selection is open. A failed
    /// refresh keeps the last snapshot visible and is retried on the next tick.
    /// Return `None` if the source hasn't changed. A loader that can block
    /// should bound its wait or observe the dismissal channel directly.
    pub fn refresh_while<R>(
        self,
        interval: Duration,
        mut load: impl FnMut(&Receiver<()>) -> Result<Option<ChoiceFrame<T>>> + Send,
        select: impl FnOnce() -> R,
    ) -> R
    where
        T: PartialEq + Send + Sync,
    {
        self.with_producer(
            move |updates, dismissed| {
                let mut failed = false;
                while dismissed.recv_timeout(interval) == Err(RecvTimeoutError::Timeout) {
                    match load(&dismissed) {
                        Ok(frame) => {
                            failed = false;
                            if let Some(frame) = frame {
                                updates.replace_if_changed(frame)?;
                            }
                        }
                        Err(error) if !failed => {
                            log::warn!("Failed to refresh live menu: {error:#}");
                            failed = true;
                        }
                        Err(_) => {}
                    }
                }
                Ok(())
            },
            select,
        )
    }

    /// Update one existing row without changing its ID, order, or the status.
    pub fn update_row(&self, id: &str, item: T) -> Result<()> {
        self.edit(|frame| frame.update_row(id, item))
    }

    /// Commit an entire edit, or leave the previous frame in place on error.
    /// Keep the callback short and do not call this handle from inside it.
    pub fn edit(&self, edit: impl FnOnce(&mut ChoiceFrame<T>) -> Result<()>) -> Result<()> {
        let mut current = self
            .frame
            .lock()
            .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?;
        let mut draft = ChoiceFrame {
            rows: current.rows.clone(),
            status: current.status.clone(),
        };
        edit(&mut draft)?;
        validate_frame(&draft, self.separator_mode)?;
        self.publish(&mut current, draft)
    }

    fn publish(&self, current: &mut Arc<ChoiceFrame<T>>, frame: ChoiceFrame<T>) -> Result<()> {
        // Notify under the lock so the receiver sees the new frame even if it
        // consumes the notification immediately. One pending wake-up suffices.
        match self.changed.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => {
                *current = Arc::new(frame);
                Ok(())
            }
            Err(TrySendError::Disconnected(())) => Err(ChoiceClosed.into()),
        }
    }
}

fn validate_frame<T: FzfSelectable>(frame: &ChoiceFrame<T>, separator_mode: bool) -> Result<()> {
    let mut ids = HashSet::new();
    for row in &frame.rows {
        ensure!(
            !row.id.trim().is_empty() && !row.id.chars().any(char::is_control),
            "Invalid choice row ID: {:?}",
            row.id
        );
        ensure!(ids.insert(&row.id), "Duplicate choice row ID: {:?}", row.id);
        ensure!(
            row.item.fzf_is_selectable() || separator_mode,
            "Live choice rows must be selectable unless the menu supports separators"
        );
    }
    ensure!(
        frame.rows.iter().any(|row| row.item.fzf_is_selectable()),
        "A live choice needs at least one selectable row"
    );
    ensure!(
        frame.rows.iter().any(|row| !row.item.fzf_is_selectable()) == separator_mode,
        "Live choice rows cannot add or remove section separators after the menu opens"
    );
    Ok(())
}

/// The usual terminal choice dialog, fed by a replaceable set of rows.
/// Live choice requires fzf 0.71 or later.
pub struct LiveSelection<T, A = ()> {
    builder: FzfBuilder,
    frame: Arc<Mutex<Arc<ChoiceFrame<T>>>>,
    changed: Receiver<()>,
    keybinds: Vec<MenuKeybind<A>>,
    separator_mode: bool,
}

impl FzfBuilder {
    /// Use a mutable choice source. The update handle may be used before or
    /// during selection. Dropping it leaves the last frame available to pick.
    ///
    /// ```ignore
    /// let mut frame = ChoiceFrame::new(vec![ChoiceRow::new("one", "Game")]);
    /// frame.status = Some("Checking backups…".into());
    /// let (choice, updates) = FzfWrapper::builder().live_items(frame)?;
    ///
    /// // Give `updates` to the producer; run `choice.select_one()` on the UI thread.
    /// updates.edit(|frame| {
    ///     frame.update_row("one", "Game · Backups available")?;
    ///     frame.status = None;
    ///     Ok(())
    /// })?;
    /// ```
    pub fn live_items<T: FzfSelectable>(
        self,
        initial: ChoiceFrame<T>,
    ) -> Result<(LiveSelection<T>, ChoiceUpdates<T>)> {
        let separator_mode = initial.rows.iter().any(|row| !row.item.fzf_is_selectable());
        validate_frame(&initial, separator_mode)?;
        let frame = Arc::new(Mutex::new(Arc::new(initial)));
        let (sender, changed) = bounded(1);
        let updates = ChoiceUpdates {
            frame: frame.clone(),
            changed: sender,
            separator_mode,
        };
        let selection = LiveSelection {
            builder: self,
            frame,
            changed,
            keybinds: Vec::new(),
            separator_mode,
        };
        Ok((selection, updates))
    }
}

impl<T> LiveSelection<T> {
    pub fn keybinds<A: Clone>(self, keybinds: &[MenuKeybind<A>]) -> LiveSelection<T, A> {
        LiveSelection {
            builder: self.builder,
            frame: self.frame,
            changed: self.changed,
            keybinds: keybinds.to_vec(),
            separator_mode: self.separator_mode,
        }
    }
}

impl<T: FzfSelectable + Clone + Send + Sync, A: Clone> LiveSelection<T, A> {
    pub fn select(self) -> Result<DialogOutcome<MenuSelection<T, A>>> {
        self.run(false)
    }

    pub fn select_many(self) -> Result<DialogOutcome<MenuSelection<T, A>>> {
        self.run(true)
    }

    fn run(self, allow_multiple: bool) -> Result<DialogOutcome<MenuSelection<T, A>>> {
        super::keybind::validate(&self.keybinds)?;
        #[cfg(test)]
        if let Some(response) = crate::menu_utils::mock::pop_mock() {
            let frame = self
                .frame
                .lock()
                .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?;
            let items = frame.rows.iter().map(|row| (*row.item).clone()).collect();
            return Ok(crate::menu_utils::mock::resolve_selection(
                response,
                items,
                &self.keybinds,
            ));
        }

        // The socket lives inside a private directory. Use a short path for
        // the Unix socket even when TMPDIR is nested deeply.
        let temp = tempfile::Builder::new()
            .prefix("ins-fzf-")
            .tempdir_in("/tmp")?;
        let socket = temp.path().join("choice.sock");
        let rows_path = temp.path().join("rows");
        let shared = &self.builder.shared;
        let mut cmd = base_fzf_command();
        configure_menu_args(&mut cmd, shared, &self.keybinds, allow_multiple, true);
        configure_preview_and_input(&mut cmd, PreviewStrategy::Mixed(HashMap::new()), &[], false);
        if self.separator_mode {
            configure_separator_mode(&mut cmd, false);
        }
        configure_wrapper_tail(&mut cmd, shared, None);
        cmd.arg("--sync")
            .arg("--track")
            .arg("--id-nth=3")
            // Future rows can carry aliases even if the initial ones don't.
            .arg("--no-hscroll")
            .arg("--header-lines=1")
            .arg("--no-header-lines-border")
            .arg(format!("--listen={}", socket.display()))
            .env_remove("FZF_API_KEY");
        if let Some(InitialCursor::Index(index)) = shared.initial_cursor {
            cmd.arg("--bind").arg(format!(
                "load:pos({})+unbind(load)",
                index.saturating_add(1)
            ));
        }
        let restore = shared
            .handoff
            .as_ref()
            .and_then(|handoff| handoff.configure(&mut cmd, 3));

        let mut rendered = RenderedChoices {
            separator_mode: self.separator_mode,
            ..RenderedChoices::default()
        };
        let mut stderr = tempfile::tempfile_in(temp.path())?;
        // Keep ownership of the child here so a failed refresh can close the
        // menu even when fzf's control socket itself is broken. Use a file for
        // stderr so only stdout needs a drain worker.
        let mut child = spawn_menu_child_with_stderr(&mut cmd, stderr.try_clone()?.into())?;
        #[cfg(target_os = "linux")]
        let _gamepad = super::gamepad::listen(
            &socket,
            shared.gamepad_navigation,
            &self.keybinds,
            super::keybind::compact_action,
        );
        let initial = self
            .frame
            .lock()
            .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?
            .clone();
        if let Some(mut restore) = restore.cloned() {
            for row in &initial.rows {
                restore.record_row(row.id());
            }
            restore.prepare()?;
        }
        let input = rendered.encode(&initial);
        let mut stdin = child
            .inner_mut()
            .stdin
            .take()
            .context("Missing fzf input")?;
        let input_open = write_menu_input(|| stdin.write_all(input.as_bytes()))?;
        drop(stdin);

        let mut output = if input_open {
            let mut stdout = child
                .inner_mut()
                .stdout
                .take()
                .context("Missing fzf output")?;
            let (done, exited) = bounded(1);
            let (cancel, cancelled) = bounded(0);
            let (refresh_done, refresh_result) = bounded(1);
            let bytes = thread::scope(|scope| -> Result<_> {
                scope.spawn(move || {
                    let mut bytes = Vec::new();
                    let result = stdout.read_to_end(&mut bytes).map(|_| bytes);
                    let _ = done.send(result);
                });
                let frame = &self.frame;
                let changed = &self.changed;
                let rendered = &mut rendered;
                let worker = scope.spawn(move || {
                    let result = drive(
                        frame, changed, initial, rendered, &socket, &rows_path, &cancelled,
                    );
                    // Closing this channel also wakes the owner if the worker panics.
                    let _ = refresh_done.send(result);
                });
                // Drain fzf's stdout while watching for a failure in the
                // refresh worker. A finished producer alone doesn't close fzf.
                let result = select_biased! {
                    recv(exited) -> output => output,
                    recv(refresh_result) -> refresh => {
                        let error = match refresh {
                            Ok(Ok(())) => None,
                            Ok(Err(error)) => Some(error),
                            Err(error) => Some(anyhow::Error::new(error).context("Choice update worker stopped")),
                        };
                        if let Some(error) = error {
                            // fzf restores the terminal on SIGINT. We still own
                            // the unreaped child, so its PID cannot be reused.
                            let process = child.inner_mut();
                            let pid = nix::unistd::Pid::from_raw(process.id() as i32);
                            if nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGINT).is_err() {
                                let _ = process.kill();
                            }
                            return Err(error);
                        }
                        exited.recv()
                    },
                };
                drop(cancel);
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Choice update worker panicked"))?;
                Ok(result.context("Choice output worker stopped")??)
            })?;
            let mut output = finish_menu_child(child)?;
            output.stdout = bytes;
            output
        } else {
            finish_menu_child(child)?
        };
        stderr.rewind()?;
        stderr.read_to_end(&mut output.stderr)?;

        let selection = resolve_fzf_output(output, &rendered.items, &self.keybinds, 5)?;
        Ok(match selection {
            DialogOutcome::Cancelled => DialogOutcome::Cancelled,
            DialogOutcome::Submitted(selection) => DialogOutcome::Submitted(MenuSelection {
                items: selection
                    .items
                    .into_iter()
                    .map(|item| (*item).clone())
                    .collect(),
                action: selection.action,
            }),
        })
    }
}

fn drive<T: FzfSelectable>(
    current: &Mutex<Arc<ChoiceFrame<T>>>,
    changed: &Receiver<()>,
    mut shown: Arc<ChoiceFrame<T>>,
    rendered: &mut RenderedChoices<T>,
    socket: &Path,
    rows_path: &Path,
    cancelled: &Receiver<()>,
) -> Result<()> {
    let action = format!(
        "reload-sync:cat -- {}",
        shell_quote(&rows_path.to_string_lossy())
    );
    loop {
        select_biased! {
            recv(cancelled) -> _ => return Ok(()),
            recv(changed) -> changed => if changed.is_err() { return Ok(()); },
        }
        let frame = current
            .lock()
            .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?
            .clone();
        if Arc::ptr_eq(&shown, &frame) {
            continue;
        }
        let mut file = tempfile::NamedTempFile::new_in(
            rows_path.parent().context("Missing choice directory")?,
        )?;
        file.write_all(rendered.encode(&frame).as_bytes())?;
        file.persist(rows_path)
            .context("Failed to publish live choice rows")?;
        let Some(stream) = connect(socket, cancelled)? else {
            return Ok(());
        };
        if let Err(error) = post_action(stream, &action) {
            // fzf can close its socket while Enter or Escape is being
            // handled; let the completed selection take precedence.
            if matches!(
                error
                    .downcast_ref::<std::io::Error>()
                    .map(std::io::Error::kind),
                Some(ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof)
            ) && matches!(
                cancelled.recv_timeout(Duration::from_millis(50)),
                Err(crossbeam_channel::RecvTimeoutError::Disconnected)
            ) {
                return Ok(());
            }
            return Err(error).context("Failed to refresh live choices");
        }
        shown = frame;
    }
}

impl<T: FzfSelectable + Clone + Send + Sync> LiveSelection<T> {
    pub fn select_one(self) -> Result<DialogOutcome<T>> {
        Ok(match self.select()? {
            DialogOutcome::Submitted(selection) => {
                DialogOutcome::Submitted(selection.into_single()?)
            }
            DialogOutcome::Cancelled => DialogOutcome::Cancelled,
        })
    }
}

struct RenderedChoices<T> {
    // Keep distinct payloads alive for the life of the dialog. fzf may
    // submit from the previous frame just as a replacement is published.
    items: HashMap<String, Arc<T>>,
    tokens: HashMap<usize, String>,
    separator_mode: bool,
}

impl<T> Default for RenderedChoices<T> {
    fn default() -> Self {
        Self {
            items: HashMap::new(),
            tokens: HashMap::new(),
            separator_mode: false,
        }
    }
}

impl<T: FzfSelectable> RenderedChoices<T> {
    fn encode(&mut self, frame: &ChoiceFrame<T>) -> String {
        // A header line travels with the rows on every reload, including a
        // blank one to clear the previous status.
        let mut input = frame
            .status
            .as_deref()
            .unwrap_or("")
            .replace(['\r', '\n', '\x1f', '\0'], " ");
        input.push('\x1f');
        input.push('\n');
        for row in &frame.rows {
            // fzf tracks column 3 (the stable row ID). On submission column 6
            // identifies the exact item version that fzf returned instead.
            let next = self.items.len();
            let token = self
                .tokens
                .entry(Arc::as_ptr(&row.item) as usize)
                .or_insert_with(|| {
                    let token = next.to_string();
                    self.items.insert(token.clone(), row.item.clone());
                    token
                });
            let line = format_mixed_row(row.item.as_ref(), &row.id, self.separator_mode, &[token]);
            input.push_str(&line);
            input.push('\n');
        }
        input
    }
}

fn connect(socket: &Path, cancelled: &Receiver<()>) -> Result<Option<UnixStream>> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match UnixStream::connect(socket) {
            Ok(stream) => return Ok(Some(stream)),
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) && Instant::now() < deadline =>
            {
                if !matches!(
                    cancelled.recv_timeout(Duration::from_millis(10)),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout)
                ) {
                    return Ok(None);
                }
            }
            Err(error) => return Err(error).context("Failed to connect to the fzf choice socket"),
        }
    }
}

fn post_action(mut stream: UnixStream, action: &str) -> Result<()> {
    let timeout = Some(Duration::from_secs(2));
    stream.set_write_timeout(timeout)?;
    stream.set_read_timeout(timeout)?;
    write!(
        stream,
        "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{action}",
        action.len()
    )?;
    let mut response = String::new();
    if BufReader::new(stream).read_line(&mut response)? == 0 {
        return Err(std::io::Error::from(ErrorKind::UnexpectedEof).into());
    }
    ensure!(
        response.split_whitespace().nth(1) == Some("200"),
        "fzf rejected a choice action: {}",
        response.trim()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_utils::{FzfWrapper, MenuKey, MockQueue};

    #[test]
    fn invalid_edits_do_not_publish_partial_changes() -> Result<()> {
        let initial = ChoiceFrame::new(vec![ChoiceRow::new("one", "Old")]);
        let (choice, updates) = FzfWrapper::builder().live_items(initial)?;

        assert!(updates.update_row("missing", "Invalid").is_err());
        assert!(
            updates
                .edit(|frame| {
                    frame.update_row("one", "Invalid")?;
                    frame.rows.push(ChoiceRow::new("one", "Duplicate"));
                    Ok(())
                })
                .is_err()
        );
        let _mock = MockQueue::new().select_index(0).guard();
        assert_eq!(choice.select_one()?, DialogOutcome::Submitted("Old"));
        assert!(updates.update_row("one", "Closed").is_err());
        Ok(())
    }

    #[test]
    fn snapshot_refresh_reuses_rows_and_skips_identical_frames() -> Result<()> {
        let initial = ChoiceFrame::from_items(["First", "Second"]).with_status("2 entries");
        let mut rendered = RenderedChoices::default();
        rendered.encode(&initial);
        let (choice, updates) = FzfWrapper::builder().live_items(initial)?;

        assert!(!updates.replace_if_changed(
            ChoiceFrame::from_items(["First", "Second"]).with_status("2 entries")
        )?);
        assert!(choice.changed.is_empty());

        assert!(updates.replace_if_changed(
            ChoiceFrame::from_items(["New", "Second", "First"]).with_status("3 entries")
        )?);
        choice.changed.try_recv()?;
        let refreshed = choice
            .frame
            .lock()
            .map_err(|_| anyhow::anyhow!("Choice frame lock poisoned"))?;
        let input = rendered.encode(&refreshed);
        assert!(input.starts_with("3 entries"));
        assert_eq!(rendered.items.len(), 3);
        Ok(())
    }

    #[test]
    fn live_choices_keep_typed_keybind_actions() -> Result<()> {
        let (choice, _updates): (LiveSelection<String>, ChoiceUpdates<String>) =
            FzfWrapper::builder().live_items(ChoiceFrame::new(vec![ChoiceRow::new(
                "one",
                "Game".to_string(),
            )]))?;
        let binds = [MenuKeybind::new(MenuKey::new("ctrl-e")?, "edit", 7u8)];
        let _mock = MockQueue::new().keybind_action("ctrl-e", vec![0]).guard();

        assert_eq!(
            choice.keybinds(&binds).select()?,
            DialogOutcome::Submitted(MenuSelection {
                items: vec!["Game".to_string()],
                action: Some(7),
            })
        );
        Ok(())
    }

    #[test]
    fn live_sections_keep_separators_out_of_selections() -> Result<()> {
        use crate::menu_utils::MenuItem;

        let initial = ChoiceFrame::new(vec![
            ChoiceRow::new("section", MenuItem::separator("Games")),
            ChoiceRow::new("game", MenuItem::entry("Game".to_string())),
        ]);
        let (choice, updates): (LiveSelection<MenuItem<String>>, _) =
            FzfWrapper::builder().live_items(initial)?;
        let _mock = MockQueue::new().select_index(1).guard();
        let selected = choice.select_one()?;
        assert!(matches!(
            selected,
            DialogOutcome::Submitted(MenuItem::Entry(ref name)) if name == "Game"
        ));

        // The renderer is configured for separators when the menu opens; a
        // later frame cannot silently switch it back to a plain list.
        assert!(
            updates
                .replace(ChoiceFrame::new(vec![ChoiceRow::new(
                    "game",
                    MenuItem::entry("Game".to_string())
                )]))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn selection_tokens_keep_the_version_that_was_displayed() -> Result<()> {
        let mut frame = ChoiceFrame::new(vec![ChoiceRow::new("one", "Old")]);
        let mut rendered = RenderedChoices::default();
        let before = rendered.encode(&frame);
        frame.update_row("one", "New")?;
        let after = rendered.encode(&frame);

        let row_fields = |input: &str| {
            let row = input.lines().nth(1).expect("missing row");
            let fields: Vec<_> = row.split('\x1f').collect();
            (fields[2].to_owned(), fields[5].to_owned())
        };
        let (old_id, old_token) = row_fields(&before);
        let (new_id, new_token) = row_fields(&after);
        assert_eq!(old_id, new_id);
        assert_eq!(*rendered.items[&old_token], "Old");
        assert_eq!(*rendered.items[&new_token], "New");
        assert_eq!(rendered.encode(&frame), after);
        Ok(())
    }

    #[test]
    #[ignore = "requires an interactive terminal and fzf"]
    fn applies_an_update_in_the_open_terminal() -> Result<()> {
        let mut initial = ChoiceFrame::new(vec![
            ChoiceRow::new("a", "Game Alpha"),
            ChoiceRow::new("b", "Game Beta"),
            ChoiceRow::new("other", "Other title"),
        ]);
        initial.status = Some("Checking backups".into());
        let (choice, updates) = FzfWrapper::builder()
            .query("Game")
            .initial_index(1)
            .live_items(initial)?;
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_secs(1));
                updates
                    .replace(ChoiceFrame::new(vec![
                        ChoiceRow::new("c", "Game Cloud only"),
                        ChoiceRow::new("d", "Game Delta"),
                        ChoiceRow::new("b", "Game Beta [backed up]"),
                        ChoiceRow::new("other", "Other title"),
                    ]))
                    .expect("update the visible choice");
            });
            assert_eq!(
                choice.select_one()?,
                DialogOutcome::Submitted("Game Beta [backed up]")
            );
            Ok(())
        })
    }
}
