//! Partition resize logic for various filesystems

mod btrfs;
mod ext;
mod ntfs;
mod other;
pub mod verification;

use crate::arch::dualboot::types::{ResizeInfo, Shrinkability};
use crate::common::blockdev::{Filesystem, ShrinkTool};
use anyhow::{Context, Result, ensure};
pub(crate) use btrfs::mounted_device;

// Re-export public functions from submodules
pub use btrfs::get_btrfs_resize_info;
pub use ext::get_ext_resize_info;
pub use ntfs::get_ntfs_resize_info;
pub use other::get_other_resize_info;
pub use verification::{ResizeStatus, ResizeVerifier};

/// Get resize information for a partition based on filesystem type
pub fn get_resize_info(
    device: &str,
    fs_type: &Filesystem,
    mount_point: Option<&str>,
) -> ResizeInfo {
    // Dispatch follows the filesystem's own answer, so this table and
    // `Filesystem::shrink_support` cannot disagree about what is supported.
    match fs_type.shrink_support().tool() {
        Some(ShrinkTool::NtfsResize) => get_ntfs_resize_info(device),
        Some(ShrinkTool::Resize2Fs) => get_ext_resize_info(device, mount_point),
        Some(ShrinkTool::Btrfs) => get_btrfs_resize_info(device, mount_point),
        None => get_other_resize_info(fs_type),
    }
}

fn probe(tool: &str, args: &[&str]) -> Result<String> {
    let output = std::process::Command::new(tool)
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .with_context(|| format!("Cannot run {tool}"))?;
    ensure!(
        output.status.success(),
        "{tool} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn field(text: &str, name: &str) -> Result<u64> {
    let mut values = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix(name));
    let value = values
        .next()
        .with_context(|| format!("Missing {name}"))?
        .trim()
        .parse()?;
    ensure!(values.next().is_none(), "Duplicate {name}");
    Ok(value)
}

/// Reserve at least 1/divisor extra bytes, rounding up.
fn with_margin(bytes: u64, divisor: u64) -> Result<u64> {
    ensure!(bytes > 0, "Empty filesystem estimate");
    bytes
        .checked_add(bytes.div_ceil(divisor))
        .context("Filesystem estimate overflow")
}

fn estimate(min: Result<u64>, prerequisite: Option<&str>) -> ResizeInfo {
    ResizeInfo {
        shrinkability: match min {
            Ok(min_size_bytes) => Shrinkability::Shrinkable { min_size_bytes },
            Err(error) => Shrinkability::MinUnknown {
                reason: format!("{error:#}"),
            },
        },
        prerequisites: prerequisite.into_iter().map(str::to_owned).collect(),
    }
}

pub(crate) fn verify_fit(
    tool: ShrinkTool,
    device: &str,
    target: u64,
    btrfs_id: Option<u64>,
) -> Result<()> {
    let actual = match tool {
        ShrinkTool::Resize2Fs => ext::size(device)?,
        ShrinkTool::NtfsResize => ntfs::size(device)?,
        ShrinkTool::Btrfs => btrfs::offline_size(device, btrfs_id)?,
    };
    ensure!(
        actual > 0 && actual <= target,
        "Filesystem occupies {actual} bytes, cannot reduce partition to {target} bytes"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::dualboot::test_utils::{MB, TestDisk};

    #[test]
    fn verify_real_filesystems_before_reducing_the_partition() -> Result<()> {
        for tool in [ShrinkTool::Resize2Fs, ShrinkTool::NtfsResize] {
            let image = TestDisk::new(128);
            let path = image.path_str();
            let target = 80 * MB;
            if tool == ShrinkTool::Resize2Fs {
                image.format_ext4()
            } else {
                image.format_ntfs()
            }
            assert!(verify_fit(tool, path, target, None).is_err());
            if tool == ShrinkTool::Resize2Fs {
                probe("e2fsck", &["-f", "-p", path])?;
                probe("resize2fs", &[path, "81920K"])?;
            } else {
                probe(
                    "ntfsresize",
                    &["--no-action", "--size", &target.to_string(), path],
                )?;
                probe(
                    "ntfsresize",
                    &["--force", "--size", &target.to_string(), path],
                )?;
            }
            verify_fit(tool, path, target, None)?;
            assert!(verify_fit(tool, path, target / 2, None).is_err());
        }
        Ok(())
    }
}
