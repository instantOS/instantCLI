//! Dual-boot disk detection, resize feasibility, and display helpers.
pub mod detection;
pub mod display;
pub(super) mod layout;
pub mod os_detection;
pub mod parsing;
pub mod resize;
pub mod types;

#[cfg(test)]
pub mod test_utils;

// Re-exports
// From types module (core data structures and utilities)
pub use types::*;

// From detection module
pub use detection::{analyze_all_disks, detect_disk, detect_disks};

// From display module
pub use display::display_disks;

// From resize module
pub use resize::{ResizeStatus, ResizeVerifier};

pub(super) const MIB: u64 = 1024 * 1024;
pub(super) const GIB: u64 = 1024 * MIB;
/// Minimum root size, excluding swap and ESP.
pub const MIN_LINUX_SIZE: u64 = 30 * GIB;
/// Minimum space requested by the resize slider, including its swap allowance.
pub(super) const MIN_DUAL_BOOT_RESIZE_BYTES: u64 = MIN_LINUX_SIZE + GIB;

pub struct DualBootDisksKey;

impl crate::arch::engine::DataKey for DualBootDisksKey {
    type Value = Vec<types::DiskInfo>;
    const NAME: &'static str = "dualboot_disks";
}
