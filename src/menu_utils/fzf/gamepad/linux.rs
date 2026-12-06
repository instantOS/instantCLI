use std::collections::BTreeMap;
use std::fs::{File, read_dir};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use evdev::{AbsoluteAxisCode, Device, EventSummary, InputEvent, KeyCode};
use nix::poll::{PollFd, PollFlags, poll};
use nix::unistd::{getpgrp, tcgetpgrp};

use super::{GamepadButton, LabelLayout};

const RESCAN_INTERVAL: Duration = Duration::from_secs(1);
const SOCKET_TIMEOUT: Duration = Duration::from_millis(100);
const HAT: AbsoluteAxisCode = AbsoluteAxisCode::ABS_HAT0Y;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Up,
    Down,
    Confirm,
    Back,
    Shortcut(GamepadButton),
}

impl Control {
    fn action(self, bindings: &[(GamepadButton, String)]) -> Option<&str> {
        match self {
            Self::Up => Some("trigger(up)"),
            Self::Down => Some("trigger(down)"),
            Self::Confirm => Some("trigger(enter)"),
            Self::Back => Some("trigger(esc)"),
            Self::Shortcut(button) => bindings
                .iter()
                .find_map(|(candidate, action)| (*candidate == button).then_some(action.as_str())),
        }
    }
}

struct Pad {
    device: Device,
    layout: LabelLayout,
    hat: Option<i32>,
}

impl Pad {
    fn open(path: &Path) -> Option<Self> {
        let device = Device::try_from(File::open(path).ok()?).ok()?;
        let keys = device.supported_keys()?;
        if !keys.contains(KeyCode::BTN_SOUTH) || !keys.contains(KeyCode::BTN_EAST) {
            return None;
        }
        device.set_nonblocking(true).ok()?;

        // Some drivers report both representations of the same D-pad.
        let digital = keys.contains(KeyCode::BTN_DPAD_UP) && keys.contains(KeyCode::BTN_DPAD_DOWN);
        let hat = (!digital)
            .then(|| device.get_absinfo().ok()?.find(|(axis, _)| *axis == HAT))
            .flatten()
            .map(|(_, info)| info.value().signum());
        let layout = device_layout(
            device.input_id().vendor(),
            device.name().unwrap_or_default(),
        );
        Some(Self {
            device,
            layout,
            hat,
        })
    }
}

fn device_layout(vendor: u16, name: &str) -> LabelLayout {
    let name = name.to_ascii_lowercase();
    match vendor {
        0x054c => LabelLayout::PlayStation,
        0x045e | 0x28de => LabelLayout::Xbox,
        _ if name.contains("xbox")
            || name.contains("x-box")
            || name.contains("steam virtual gamepad") =>
        {
            LabelLayout::Xbox
        }
        _ => LabelLayout::Generic,
    }
}

fn control(event: InputEvent, layout: LabelLayout, hat: &mut Option<i32>) -> Option<Control> {
    use Control::*;
    use GamepadButton::*;
    match event.destructure() {
        EventSummary::Key(_, code, 1) => Some(match code {
            KeyCode::BTN_SOUTH => Confirm,
            KeyCode::BTN_EAST => Back,
            KeyCode::BTN_NORTH if layout == LabelLayout::Xbox => Shortcut(West),
            KeyCode::BTN_WEST if layout == LabelLayout::Xbox => Shortcut(North),
            KeyCode::BTN_WEST => Shortcut(West),
            KeyCode::BTN_NORTH => Shortcut(North),
            KeyCode::BTN_TL => Shortcut(LeftShoulder),
            KeyCode::BTN_TR => Shortcut(RightShoulder),
            KeyCode::BTN_DPAD_UP if hat.is_none() => Up,
            KeyCode::BTN_DPAD_DOWN if hat.is_none() => Down,
            _ => return None,
        }),
        EventSummary::AbsoluteAxis(_, HAT, value) => {
            let previous = hat.as_mut()?;
            let direction = value.signum();
            let previous = std::mem::replace(previous, direction);
            match direction {
                -1 if previous != direction => Some(Up),
                1 if previous != direction => Some(Down),
                _ => None,
            }
        }
        _ => None,
    }
}

fn scan(pads: &mut BTreeMap<PathBuf, Pad>) {
    if let Ok(entries) = read_dir("/dev/input") {
        for entry in entries.flatten() {
            if !entry.file_name().as_encoded_bytes().starts_with(b"event") {
                continue;
            }
            let path = entry.path();
            if !pads.contains_key(&path)
                && let Some(pad) = Pad::open(&path)
            {
                pads.insert(path, pad);
            }
        }
    }
}

pub(super) fn label_layout() -> LabelLayout {
    let mut pads = BTreeMap::new();
    scan(&mut pads);
    let mut layouts = pads.values().map(|pad| pad.layout);
    let first = layouts.next().unwrap_or(LabelLayout::Generic);
    if layouts.all(|layout| layout == first) {
        first
    } else {
        LabelLayout::Generic
    }
}

pub(in crate::menu_utils::fzf) struct Reader {
    cancel: Option<UnixStream>,
    worker: Option<JoinHandle<()>>,
}

impl Reader {
    pub(super) fn start(socket: &Path, bindings: &[(GamepadButton, String)]) -> Option<Self> {
        let result = (|| {
            let (cancel, wake) = UnixStream::pair()?;
            let socket = socket.to_owned();
            let bindings = bindings.to_vec();
            let worker = thread::Builder::new()
                .name("ins-fzf-gamepad".into())
                .spawn(move || listen(&socket, &bindings, &wake))?;
            Ok::<_, io::Error>(Self {
                cancel: Some(cancel),
                worker: Some(worker),
            })
        })();
        if let Err(ref error) = result
            && crate::ui::is_debug_enabled()
        {
            eprintln!("Gamepad input unavailable: {error}");
        }
        result.ok()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Closing the peer wakes poll immediately, even with no pads connected.
        drop(self.cancel.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn listen(socket: &Path, bindings: &[(GamepadButton, String)], wake: &UnixStream) {
    let mut pads = BTreeMap::new();
    let mut active = None;
    let mut next_scan = Instant::now();
    let tty = File::open("/dev/tty").ok();
    loop {
        if Instant::now() >= next_scan {
            scan(&mut pads);
            next_scan = Instant::now() + RESCAN_INTERVAL;
        }

        let ready = {
            let mut fds = Vec::with_capacity(pads.len() + 1);
            fds.push(PollFd::new(wake.as_fd(), PollFlags::POLLIN));
            fds.extend(
                pads.values()
                    .map(|pad| PollFd::new(pad.device.as_fd(), PollFlags::POLLIN)),
            );
            let timeout = next_scan.saturating_duration_since(Instant::now());
            match poll(&mut fds, timeout.as_millis().clamp(1, 1000) as u16) {
                Ok(_) if fds[0].any().unwrap_or(true) => return,
                Ok(_) => fds[1..]
                    .iter()
                    .map(|fd| fd.revents().unwrap_or(PollFlags::POLLERR))
                    .collect::<Vec<_>>(),
                Err(nix::errno::Errno::EINTR) => continue,
                Err(_) => return,
            }
        };

        // Avoid reacting while the shell has suspended or backgrounded the picker.
        let foreground = tty
            .as_ref()
            .is_none_or(|tty| tcgetpgrp(tty).is_ok_and(|group| group == getpgrp()));
        let mut disconnected = Vec::new();
        for ((path, pad), events) in pads.iter_mut().zip(ready) {
            if events.intersects(PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL) {
                disconnected.push(path.clone());
                continue;
            }
            if !events.contains(PollFlags::POLLIN) {
                continue;
            }
            match pad.device.fetch_events() {
                Ok(events) => {
                    for event in events {
                        if let Some(action) = control(event, pad.layout, &mut pad.hat)
                            .and_then(|event| event.action(bindings))
                            && foreground
                            && active.as_ref().is_none_or(|owner| owner == path)
                            && post_action(socket, action).is_ok()
                        {
                            // A physical controller and its Steam virtual pad can
                            // report the same press. Use one device per picker.
                            active.get_or_insert_with(|| path.clone());
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => disconnected.push(path.clone()),
            }
        }
        for path in disconnected {
            pads.remove(&path);
            if active.as_ref() == Some(&path) {
                active = None;
            }
        }
    }
}

fn post_action(socket: &Path, action: &str) -> io::Result<()> {
    let mut conn = UnixStream::connect(socket)?;
    conn.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    conn.set_write_timeout(Some(SOCKET_TIMEOUT))?;
    write!(
        conn,
        "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{action}",
        action.len()
    )?;
    let mut status = String::new();
    BufReader::new(conn).read_line(&mut status)?;
    if status.starts_with("HTTP/1.1 200 ") {
        Ok(())
    } else {
        Err(io::Error::other("fzf did not accept the gamepad action"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::{AbsoluteAxisEvent, KeyEvent};

    #[test]
    fn face_buttons_follow_physical_position_on_xbox_and_playstation() {
        let button = |code, layout| control(KeyEvent::new(code, 1).into(), layout, &mut None);
        let xbox = device_layout(0x045e, "Xbox Wireless Controller");
        let deck = device_layout(0x28de, "Steam Deck");
        let playstation = device_layout(0x054c, "DualSense Wireless Controller");
        for layout in [xbox, deck] {
            assert_eq!(
                button(KeyCode::BTN_NORTH, layout),
                Some(Control::Shortcut(GamepadButton::West))
            );
            assert_eq!(
                button(KeyCode::BTN_WEST, layout),
                Some(Control::Shortcut(GamepadButton::North))
            );
            assert_eq!(button(KeyCode::BTN_SOUTH, layout), Some(Control::Confirm));
        }
        assert_eq!(
            button(KeyCode::BTN_WEST, playstation),
            Some(Control::Shortcut(GamepadButton::West))
        );
        assert_eq!(
            button(KeyCode::BTN_NORTH, playstation),
            Some(Control::Shortcut(GamepadButton::North))
        );
        assert_eq!(button(KeyCode::BTN_EAST, playstation), Some(Control::Back));
    }

    #[test]
    fn dpad_accepts_one_representation_and_ignores_held_buttons() {
        let mut hat = Some(-1);
        for (value, expected) in [
            (-1, None),
            (0, None),
            (1, Some(Control::Down)),
            (1, None),
            (-1, Some(Control::Up)),
        ] {
            assert_eq!(
                control(
                    AbsoluteAxisEvent::new(HAT, value).into(),
                    LabelLayout::Xbox,
                    &mut hat
                ),
                expected
            );
        }
        let down = KeyCode::BTN_DPAD_DOWN;
        assert_eq!(
            control(KeyEvent::new(down, 1).into(), LabelLayout::Xbox, &mut hat),
            None
        );
        assert_eq!(
            control(KeyEvent::new(down, 1).into(), LabelLayout::Xbox, &mut None),
            Some(Control::Down)
        );
        assert_eq!(
            control(KeyEvent::new(down, 2).into(), LabelLayout::Xbox, &mut None),
            None
        );
        assert_eq!(
            control(
                AbsoluteAxisEvent::new(HAT, 1).into(),
                LabelLayout::Xbox,
                &mut None
            ),
            None
        );
    }
}
