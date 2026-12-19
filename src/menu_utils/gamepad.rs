//! Shared Linux evdev gamepad input and controller-layout detection.
//!
//! Menus opt into gamepad navigation explicitly. Presence and layout detection
//! is cached per process (and refreshed by active listeners) so menus without
//! controller support never scan `/dev/input`, and opted-in menus do not rescan
//! synchronously on every launch.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;

/// Physical buttons available for custom shortcuts. The D-pad and the bottom
/// and right face buttons are reserved for navigation, confirm, and back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadButton {
    West,
    North,
    LeftShoulder,
    RightShoulder,
}

/// Human-readable label layout chosen for the detected controller family.
///
/// `Generic` means controllers with different layouts are connected, or a
/// controller whose family could not be identified. It is distinct from no
/// controller being connected, which is represented by `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelLayout {
    Xbox,
    PlayStation,
    Generic,
}

impl LabelLayout {
    pub fn label(self, button: GamepadButton) -> &'static str {
        use GamepadButton::*;
        match (self, button) {
            (Self::Xbox, West) => "X",
            (Self::Xbox, North) => "Y",
            (Self::Xbox, LeftShoulder) => "LB",
            (Self::Xbox, RightShoulder) => "RB",
            (Self::PlayStation, West) => "Square",
            (Self::PlayStation, North) => "Triangle",
            (Self::PlayStation, LeftShoulder) => "L1",
            (Self::PlayStation, RightShoulder) => "R1",
            (Self::Generic, West) => "X / Square",
            (Self::Generic, North) => "Y / Triangle",
            (Self::Generic, LeftShoulder) => "LB / L1",
            (Self::Generic, RightShoulder) => "RB / R1",
        }
    }

    pub fn confirm_label(self) -> &'static str {
        match self {
            Self::Xbox => "A",
            Self::PlayStation => "Cross",
            Self::Generic => "A / Cross",
        }
    }

    pub fn back_label(self) -> &'static str {
        match self {
            Self::Xbox => "B",
            Self::PlayStation => "Circle",
            Self::Generic => "B / Circle",
        }
    }
}

/// Platform-independent controller input emitted by the evdev listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Shortcut(GamepadButton),
}

const LAYOUT_CACHE_TTL: Duration = Duration::from_secs(5);

struct CachedLayout {
    layout: Option<LabelLayout>,
    checked_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerState {
    Unknown,
    Absent,
    Present(LabelLayout),
}

static LAYOUT_CACHE: OnceLock<Mutex<Option<CachedLayout>>> = OnceLock::new();

fn layout_cache() -> &'static Mutex<Option<CachedLayout>> {
    LAYOUT_CACHE.get_or_init(|| Mutex::new(None))
}

fn fresh_cached_layout() -> Option<Option<LabelLayout>> {
    let cache = layout_cache().lock().ok()?;
    let cached = cache.as_ref()?;
    (cached.checked_at.elapsed() < LAYOUT_CACHE_TTL).then_some(cached.layout)
}

/// Snapshot the cached controller state without performing device I/O.
///
/// `Unknown` means no recent scan is available; callers that can scan
/// asynchronously should treat it like "possibly present".
pub fn controller_state() -> ControllerState {
    match fresh_cached_layout() {
        Some(Some(layout)) => ControllerState::Present(layout),
        Some(None) => ControllerState::Absent,
        None => ControllerState::Unknown,
    }
}

/// Return the detected controller layout, or `None` when no controller is
/// connected. Results are cached briefly per process; active input listeners
/// refresh the cache on each scan so menus opened while a listener is running
/// observe hot-plug changes.
pub fn label_layout() -> Option<LabelLayout> {
    #[cfg(target_os = "linux")]
    {
        if let Some(cached) = fresh_cached_layout() {
            return cached;
        }

        let layout = linux::detect_label_layout();
        publish_label_layout(layout);
        layout
    }

    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
pub(super) fn publish_label_layout(layout: Option<LabelLayout>) {
    if let Ok(mut cache) = layout_cache().lock() {
        *cache = Some(CachedLayout {
            layout,
            checked_at: Instant::now(),
        });
    }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::Reader;

#[cfg(not(target_os = "linux"))]
pub(crate) struct Reader;

#[cfg(not(target_os = "linux"))]
impl Reader {
    pub(crate) fn start(_handler: impl Fn(Control) -> bool + Send + 'static) -> Option<Self> {
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn layout_labels_distinguish_absent_from_generic() {
        assert_eq!(LabelLayout::Xbox.label(GamepadButton::West), "X");
        assert_eq!(
            LabelLayout::PlayStation.label(GamepadButton::West),
            "Square"
        );
        assert_eq!(
            LabelLayout::Generic.label(GamepadButton::West),
            "X / Square"
        );
        assert_eq!(LabelLayout::Xbox.confirm_label(), "A");
        assert_eq!(LabelLayout::PlayStation.back_label(), "Circle");
        assert_eq!(LabelLayout::Generic.confirm_label(), "A / Cross");
    }
}
