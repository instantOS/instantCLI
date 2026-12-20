use super::{field, probe, with_margin};
use crate::arch::dualboot::types::ResizeInfo;
use anyhow::{Context, Result, ensure};

fn geometry(output: &str) -> Result<(u64, u64, u64)> {
    let size = field(output, "Block size:")?;
    let count = field(output, "Block count:")?;
    let free = field(output, "Free blocks:")?;
    ensure!(
        (1024..=65536).contains(&size) && size.is_power_of_two() && free < count,
        "Invalid ext filesystem geometry"
    );
    let bytes = count.checked_mul(size).context("ext size overflow")?;
    Ok((bytes, size, count - free))
}

pub(super) fn size(device: &str) -> Result<u64> {
    Ok(geometry(&probe("dumpe2fs", &["-h", device])?)?.0)
}

fn minimum(device: &str) -> Result<u64> {
    let (bytes, block, used) = geometry(&probe("dumpe2fs", &["-h", device])?)?;
    let estimate = field(
        &probe("resize2fs", &["-P", device])?,
        "Estimated minimum size of the filesystem:",
    )?;
    ensure!(
        estimate > 0 && estimate <= bytes / block,
        "Invalid resize2fs estimate"
    );
    with_margin(estimate.max(used) * block, 5)
}

pub fn get_ext_resize_info(device: &str, mount_point: Option<&str>) -> ResizeInfo {
    super::estimate(
        minimum(device),
        mount_point.map(|_| "Unmount filesystem before resizing"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::dualboot::types::Shrinkability;
    #[test]
    fn rejects_incomplete_and_inconsistent_geometry() {
        for sample in [
            "",
            "Block count: 10",
            "Block size: 4096\nFree blocks: 1",
            "Block size: 4096\nBlock count: 5\nFree blocks: 6",
            "Block size: 4096\nBlock count: 18446744073709551615\nFree blocks: 1",
        ] {
            assert!(geometry(sample).is_err());
        }
    }

    use crate::arch::dualboot::test_utils::TestDisk;

    #[test]
    fn test_get_ext_resize_info_e2e() {
        let disk = TestDisk::new(100);
        disk.format_ext4();

        let info = get_ext_resize_info(disk.path_str(), None);
        assert!(matches!(
            info.shrinkability,
            Shrinkability::Shrinkable { .. }
        ));
        assert_eq!(info.prerequisites.len(), 0);
    }

    #[test]
    fn test_get_ext_resize_info_mounted_e2e() {
        let disk = TestDisk::new(100);
        disk.format_ext4();

        // Simulate it being mounted
        let info = get_ext_resize_info(disk.path_str(), Some("/mnt/test"));
        assert!(matches!(
            info.shrinkability,
            Shrinkability::Shrinkable { .. }
        ));
        assert!(
            info.prerequisites
                .contains(&"Unmount filesystem before resizing".to_string())
        );
    }
}
