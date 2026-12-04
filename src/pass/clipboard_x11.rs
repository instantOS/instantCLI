use std::collections::HashMap;
use std::os::fd::AsFd as _;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
    Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, NONE};

use crate::common::clipboard::PASSWORD_MANAGER_HINT;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        TIMESTAMP,
        INCR,
        UTF8_STRING,
        TEXT,
        text_utf8: b"text/plain;charset=utf-8",
        text_plain: b"text/plain",
    }
}

pub(super) fn own(data: &[u8], timeout: Option<Duration>) -> Result<()> {
    let (conn, screen) = x11rb::connect(None).context("Failed to connect to the X11 clipboard")?;
    let atoms = Atoms::new(&conn)?.reply()?;
    let sensitive = conn
        .intern_atom(false, PASSWORD_MANAGER_HINT.as_bytes())?
        .reply()?
        .atom;
    let window = conn.generate_id()?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        conn.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?
    .check()?;

    // A property event gives us the server time for ICCCM TIMESTAMP replies.
    conn.change_property8(
        PropMode::REPLACE,
        window,
        atoms.TIMESTAMP,
        AtomEnum::INTEGER,
        &[],
    )?
    .check()?;
    let timestamp = loop {
        if let Event::PropertyNotify(event) = conn.wait_for_event()? {
            break event.time;
        }
    };
    conn.set_selection_owner(window, atoms.CLIPBOARD, timestamp)?
        .check()?;
    ensure!(
        conn.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner == window,
        "Could not acquire the X11 clipboard selection"
    );

    let mut selection = Selection {
        conn: &conn,
        atoms,
        sensitive,
        timestamp,
        data,
        latin1: std::str::from_utf8(data).ok().and_then(|text| {
            text.chars()
                .map(|ch| u8::try_from(u32::from(ch)).ok())
                .collect()
        }),
        // Leave room for the ChangeProperty request header.
        chunk_size: conn
            .maximum_request_bytes()
            .saturating_sub(32)
            .min(64 * 1024),
        transfers: HashMap::new(),
    };
    let acquired = Instant::now();
    super::clipboard::report_ready()?;
    loop {
        let wait = match timeout {
            Some(timeout) => {
                let remaining = timeout.saturating_sub(acquired.elapsed());
                if remaining.is_zero() {
                    return Ok(());
                }
                PollTimeout::try_from(remaining).unwrap_or(PollTimeout::MAX)
            }
            None => PollTimeout::NONE,
        };
        match conn.poll_for_event()? {
            Some(Event::SelectionClear(event)) if event.selection == selection.atoms.CLIPBOARD => {
                return Ok(());
            }
            Some(Event::SelectionRequest(request)) => selection.reply(request)?,
            Some(Event::PropertyNotify(event)) if event.state == Property::DELETE => {
                selection.send_chunk(event.window, event.atom)?;
            }
            Some(Event::DestroyNotify(event)) => {
                selection
                    .transfers
                    .retain(|(window, _), _| *window != event.window);
            }
            Some(_) => (),
            None => {
                let mut fds = [PollFd::new(conn.stream().as_fd(), PollFlags::POLLIN)];
                if let Err(error) = poll(&mut fds, wait)
                    && error != nix::errno::Errno::EINTR
                {
                    return Err(error.into());
                }
            }
        }
        // Closing this connection releases only selections owned by our window.
    }
}

struct Selection<'a> {
    conn: &'a RustConnection,
    atoms: Atoms,
    sensitive: Atom,
    timestamp: u32,
    data: &'a [u8],
    latin1: Option<Vec<u8>>,
    chunk_size: usize,
    transfers: HashMap<(Window, Atom), (Atom, usize)>,
}

impl Selection<'_> {
    fn reply(&mut self, request: SelectionRequestEvent) -> Result<()> {
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let success = request.selection == self.atoms.CLIPBOARD
            && self
                .write_property(request.requestor, property, request.target)
                .unwrap_or(false);
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if success { property } else { NONE },
        };
        // The requester may have closed its window before the reply.
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, event)?;
        self.conn.flush()?;
        Ok(())
    }

    fn write_property(&mut self, window: Window, property: Atom, target: Atom) -> Result<bool> {
        let atoms = &self.atoms;
        if target == atoms.TARGETS {
            let mut offered = vec![
                atoms.TARGETS,
                atoms.TIMESTAMP,
                atoms.UTF8_STRING,
                atoms.TEXT,
                atoms.text_plain,
                atoms.text_utf8,
                self.sensitive,
            ];
            if self.latin1.is_some() {
                offered.push(AtomEnum::STRING.into());
            }
            self.conn
                .change_property32(
                    PropMode::REPLACE,
                    window,
                    property,
                    AtomEnum::ATOM,
                    &offered,
                )?
                .check()?;
        } else if target == atoms.TIMESTAMP {
            self.conn
                .change_property32(
                    PropMode::REPLACE,
                    window,
                    property,
                    AtomEnum::INTEGER,
                    &[self.timestamp],
                )?
                .check()?;
        } else if target == self.sensitive {
            self.conn
                .change_property8(PropMode::REPLACE, window, property, target, b"secret")?
                .check()?;
        } else if let Some((format, data)) = self.text(target) {
            if data.len() <= self.chunk_size {
                self.conn
                    .change_property8(PropMode::REPLACE, window, property, format, data)?
                    .check()?;
            } else {
                self.conn
                    .change_window_attributes(
                        window,
                        &ChangeWindowAttributesAux::new()
                            .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
                    )?
                    .check()?;
                self.conn
                    .change_property32(
                        PropMode::REPLACE,
                        window,
                        property,
                        atoms.INCR,
                        &[data.len().try_into()?],
                    )?
                    .check()?;
                self.transfers.insert((window, property), (target, 0));
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn send_chunk(&mut self, window: Window, property: Atom) -> Result<()> {
        let key = (window, property);
        let Some((target, offset)) = self.transfers.remove(&key) else {
            return Ok(());
        };
        let Some((format, data)) = self.text(target) else {
            return Ok(());
        };
        let end = (offset + self.chunk_size).min(data.len());
        let reply = self.conn.change_property8(
            PropMode::REPLACE,
            window,
            property,
            format,
            &data[offset..end],
        )?;
        if reply.check().is_ok() && offset < end {
            self.transfers.insert(key, (target, end));
        }
        Ok(())
    }

    fn text(&self, target: Atom) -> Option<(Atom, &[u8])> {
        if target == Atom::from(AtomEnum::STRING) {
            return self.latin1.as_deref().map(|data| (target, data));
        }
        if [
            self.atoms.TEXT,
            self.atoms.UTF8_STRING,
            self.atoms.text_plain,
            self.atoms.text_utf8,
        ]
        .contains(&target)
        {
            let format = if target == self.atoms.TEXT {
                self.atoms.UTF8_STRING
            } else {
                target
            };
            return Some((format, self.data));
        }
        None
    }
}
