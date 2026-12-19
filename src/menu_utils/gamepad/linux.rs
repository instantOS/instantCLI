use std::collections::BTreeMap;
use std::fs::{File, read_dir};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use evdev::{AbsoluteAxisCode, Device, EventSummary, InputEvent, KeyCode};
use nix::poll::{PollFd, PollFlags, poll};
use nix::unistd::{getpgrp, tcgetpgrp};

use super::{Control, GamepadButton, LabelLayout, publish_label_layout};

const RESCAN_INTERVAL: Duration = Duration::from_secs(1);
const HAT_X: AbsoluteAxisCode = AbsoluteAxisCode::ABS_HAT0X;
const HAT_Y: AbsoluteAxisCode = AbsoluteAxisCode::ABS_HAT0Y;

struct Pad {
    device: Device,
    layout: LabelLayout,
    hat_x: Option<i32>,
    hat_y: Option<i32>,
}

impl Pad {
    fn open(path: &Path) -> Option<Self> {
        let device = Device::try_from(File::open(path).ok()?).ok()?;
        let keys = device.supported_keys()?;
        if !keys.contains(KeyCode::BTN_SOUTH) || !keys.contains(KeyCode::BTN_EAST) {
            return None;
        }
        device.set_nonblocking(true).ok()?;

        // Some drivers report both the digital button and the analogue hat
        // for the same D-pad. Prefer the digital buttons when both are
        // advertised; otherwise the hat axis owns that direction so a single
        // press is not emitted twice.
        let digital_x =
            keys.contains(KeyCode::BTN_DPAD_LEFT) && keys.contains(KeyCode::BTN_DPAD_RIGHT);
        let digital_y =
            keys.contains(KeyCode::BTN_DPAD_UP) && keys.contains(KeyCode::BTN_DPAD_DOWN);
        let mut hat_x = None;
        let mut hat_y = None;
        if (!digital_x || !digital_y)
            && let Ok(absinfo) = device.get_absinfo()
        {
            for (axis, info) in absinfo {
                let value = info.value().signum();
                if axis == HAT_X && !digital_x {
                    hat_x = Some(value);
                } else if axis == HAT_Y && !digital_y {
                    hat_y = Some(value);
                }
            }
        }
        let layout = device_layout(
            device.input_id().vendor(),
            device.name().unwrap_or_default(),
        );
        Some(Self {
            device,
            layout,
            hat_x,
            hat_y,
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

fn control(
    event: InputEvent,
    layout: LabelLayout,
    hat_y: &mut Option<i32>,
    hat_x: &mut Option<i32>,
) -> Option<Control> {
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
            KeyCode::BTN_DPAD_UP if hat_y.is_none() => Up,
            KeyCode::BTN_DPAD_DOWN if hat_y.is_none() => Down,
            KeyCode::BTN_DPAD_LEFT if hat_x.is_none() => Left,
            KeyCode::BTN_DPAD_RIGHT if hat_x.is_none() => Right,
            _ => return None,
        }),
        EventSummary::AbsoluteAxis(_, HAT_Y, value) => {
            let previous = hat_y.as_mut()?;
            let direction = value.signum();
            let previous = std::mem::replace(previous, direction);
            match direction {
                -1 if previous != direction => Some(Up),
                1 if previous != direction => Some(Down),
                _ => None,
            }
        }
        EventSummary::AbsoluteAxis(_, HAT_X, value) => {
            let previous = hat_x.as_mut()?;
            let direction = value.signum();
            let previous = std::mem::replace(previous, direction);
            match direction {
                -1 if previous != direction => Some(Left),
                1 if previous != direction => Some(Right),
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

fn pads_layout(pads: &BTreeMap<PathBuf, Pad>) -> Option<LabelLayout> {
    let mut layouts = pads.values().map(|pad| pad.layout);
    let first = layouts.next()?;
    if layouts.all(|layout| layout == first) {
        Some(first)
    } else {
        Some(LabelLayout::Generic)
    }
}

fn scan_and_publish(pads: &mut BTreeMap<PathBuf, Pad>) {
    scan(pads);
    publish_label_layout(pads_layout(pads));
}

pub(super) fn detect_label_layout() -> Option<LabelLayout> {
    let mut pads = BTreeMap::new();
    scan(&mut pads);
    pads_layout(&pads)
}

pub(crate) struct Reader {
    cancel: Option<UnixStream>,
    worker: Option<JoinHandle<()>>,
}

impl Reader {
    /// Start listening for controller input. `handler` runs on the listener
    /// thread and returns true only when the input was accepted (used to
    /// deduplicate a physical controller and its virtual Steam pad).
    pub(crate) fn start(handler: impl Fn(Control) -> bool + Send + 'static) -> Option<Self> {
        let result = (|| {
            let (cancel, wake) = UnixStream::pair()?;
            let worker = thread::Builder::new()
                .name("ins-gamepad".into())
                .spawn(move || listen(handler, &wake))?;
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

fn listen(handler: impl Fn(Control) -> bool, wake: &UnixStream) {
    let mut pads = BTreeMap::new();
    let mut active = None;
    let mut next_scan = Instant::now();
    let tty = File::open("/dev/tty").ok();
    loop {
        if Instant::now() >= next_scan {
            scan_and_publish(&mut pads);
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

        // Avoid reacting while the shell has suspended or backgrounded the UI.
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
                        if let Some(control) =
                            control(event, pad.layout, &mut pad.hat_y, &mut pad.hat_x)
                            && foreground
                            && active.as_ref().is_none_or(|owner| owner == path)
                            && handler(control)
                        {
                            // A physical controller and its Steam virtual pad can
                            // report the same press. Use one device per UI.
                            active.get_or_insert_with(|| path.clone());
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => disconnected.push(path.clone()),
            }
        }
        let mut removed = false;
        for path in disconnected {
            pads.remove(&path);
            removed = true;
            if active.as_ref() == Some(&path) {
                active = None;
            }
        }
        if removed {
            publish_label_layout(pads_layout(&pads));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::{AbsoluteAxisEvent, KeyEvent};

    #[test]
    fn face_buttons_follow_physical_position_on_xbox_and_playstation() {
        let button =
            |code, layout| control(KeyEvent::new(code, 1).into(), layout, &mut None, &mut None);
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
    fn dpad_y_accepts_one_representation_and_ignores_held_buttons() {
        let mut hat_y = Some(-1);
        for (value, expected) in [
            (-1, None),
            (0, None),
            (1, Some(Control::Down)),
            (1, None),
            (-1, Some(Control::Up)),
        ] {
            assert_eq!(
                control(
                    AbsoluteAxisEvent::new(HAT_Y, value).into(),
                    LabelLayout::Xbox,
                    &mut hat_y,
                    &mut None,
                ),
                expected
            );
        }
        let down = KeyCode::BTN_DPAD_DOWN;
        assert_eq!(
            control(
                KeyEvent::new(down, 1).into(),
                LabelLayout::Xbox,
                &mut hat_y,
                &mut None,
            ),
            None
        );
        assert_eq!(
            control(
                KeyEvent::new(down, 1).into(),
                LabelLayout::Xbox,
                &mut None,
                &mut None,
            ),
            Some(Control::Down)
        );
        assert_eq!(
            control(
                KeyEvent::new(down, 2).into(),
                LabelLayout::Xbox,
                &mut None,
                &mut None,
            ),
            None
        );
        assert_eq!(
            control(
                AbsoluteAxisEvent::new(HAT_Y, 1).into(),
                LabelLayout::Xbox,
                &mut None,
                &mut None,
            ),
            None
        );
    }

    #[test]
    fn dpad_x_accepts_one_representation_and_emits_left_right() {
        let mut hat_x = Some(0);
        for (value, expected) in [
            (0, None),
            (-1, Some(Control::Left)),
            (-1, None),
            (0, None),
            (1, Some(Control::Right)),
            (1, None),
            (-1, Some(Control::Left)),
        ] {
            assert_eq!(
                control(
                    AbsoluteAxisEvent::new(HAT_X, value).into(),
                    LabelLayout::PlayStation,
                    &mut None,
                    &mut hat_x,
                ),
                expected
            );
        }
        let right = KeyCode::BTN_DPAD_RIGHT;
        assert_eq!(
            control(
                KeyEvent::new(right, 1).into(),
                LabelLayout::Xbox,
                &mut None,
                &mut hat_x,
            ),
            None
        );
        assert_eq!(
            control(
                KeyEvent::new(right, 1).into(),
                LabelLayout::Xbox,
                &mut None,
                &mut None,
            ),
            Some(Control::Right)
        );
        assert_eq!(
            control(
                AbsoluteAxisEvent::new(HAT_X, 1).into(),
                LabelLayout::Xbox,
                &mut None,
                &mut None,
            ),
            None
        );
    }
}
