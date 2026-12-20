//! Automatic resizing is limited to a single, identified Btrfs member.
use super::{estimate, field, probe, with_margin};
use crate::arch::dualboot::types::ResizeInfo;
use anyhow::{Context, Result, ensure};

fn member(output: &str, device: &str) -> Result<(u64, u64)> {
    let mut counts = output
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Total devices "));
    ensure!(
        counts.next().and_then(|v| v.split_whitespace().next()) == Some("1")
            && counts.next().is_none(),
        "Expected a single-device Btrfs filesystem"
    );
    let mut rows = output
        .lines()
        .filter_map(|line| line.trim().strip_prefix("devid "));
    let fields: Vec<_> = rows
        .next()
        .context("Missing Btrfs member")?
        .split_whitespace()
        .collect();
    let [id, "size", size, "used", _, "path", path] = fields.as_slice() else {
        anyhow::bail!("Malformed Btrfs member")
    };
    ensure!(
        *path == device && rows.next().is_none(),
        "Btrfs mount does not uniquely identify {device}"
    );
    let id = id.parse()?;
    let size = size.parse()?;
    ensure!(id > 0 && size > 0, "Invalid Btrfs device information");
    Ok((id, size))
}

pub(crate) fn mounted_device(device: &str, point: &str) -> Result<(u64, u64)> {
    ensure!(
        point.starts_with('/') && point != "/",
        "Expected a separate Btrfs mount"
    );
    member(
        &probe("btrfs", &["filesystem", "show", "--raw", point])?,
        device,
    )
}

fn minimum(device: &str, mount: Option<&str>) -> Result<u64> {
    let point = mount.context("Btrfs requires a mounted single-device filesystem")?;
    let (id, size) = mounted_device(device, point)?;
    let output = probe(
        "btrfs",
        &[
            "inspect-internal",
            "min-dev-size",
            "--id",
            &id.to_string(),
            point,
        ],
    )?;
    let (bytes, _) = output
        .trim()
        .split_once(" bytes")
        .context("Unknown Btrfs minimum")?;
    let minimum = bytes.parse()?;
    ensure!(minimum <= size, "Invalid Btrfs minimum");
    with_margin(minimum, 10)
}

pub fn get_btrfs_resize_info(device: &str, mount: Option<&str>) -> ResizeInfo {
    estimate(
        minimum(device, mount),
        Some("The installer shrinks Btrfs online, then unmounts it to verify the device size."),
    )
}

pub(super) fn offline_size(device: &str, id: Option<u64>) -> Result<u64> {
    let output = probe("btrfs", &["inspect-internal", "dump-super", device])?;
    let actual_id = field(&output, "dev_item.devid")?;
    ensure!(
        field(&output, "num_devices")? == 1
            && actual_id > 0
            && id.is_none_or(|expected| actual_id == expected),
        "Btrfs membership changed during resize"
    );
    field(&output, "dev_item.total_bytes")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_device_count_path_and_id() {
        let text = "Total devices 1 FS bytes used 100\n devid 7 size 5000 used 200 path /dev/vda1";
        assert_eq!(member(text, "/dev/vda1").unwrap(), (7, 5000));
        assert!(member(text, "/dev/vda2").is_err());
        assert!(member(&text.replace("devices 1", "devices 2"), "/dev/vda1").is_err());
        assert!(member(&format!("{text}\n{text}"), "/dev/vda1").is_err());
    }
}
