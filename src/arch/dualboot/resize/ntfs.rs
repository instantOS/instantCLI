//! NTFS resize detection

use crate::arch::dualboot::types::{ResizeInfo, Shrinkability};
use anyhow::{Context, Result, ensure};
use std::process::Command;

/// Get NTFS resize information using ntfsresize
pub fn get_ntfs_resize_info(device: &str) -> ResizeInfo {
    let output = Command::new("ntfsresize")
        .env("LC_ALL", "C")
        .args(["--info", device])
        .output();

    match output {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);

            if !output.status.success() {
                if stderr.contains("hibernat") || stdout.contains("hibernat") {
                    return ResizeInfo {
                        shrinkability: Shrinkability::NotShrinkable {
                            reason: "Windows is hibernated".to_string(),
                        },
                        prerequisites: vec![
                            "Boot into Windows".to_string(),
                            "Disable Fast Startup in Power Options".to_string(),
                            "Run: shutdown /s /f /t 0".to_string(),
                        ],
                    };
                }
                if stderr.contains("inconsistent") || stdout.contains("inconsistent") {
                    return ResizeInfo {
                        shrinkability: Shrinkability::NotShrinkable {
                            reason: "NTFS filesystem has errors".to_string(),
                        },
                        prerequisites: vec![
                            "Boot into Windows".to_string(),
                            "Run: chkdsk /f C:".to_string(),
                        ],
                    };
                }
                return ResizeInfo {
                    shrinkability: Shrinkability::MinUnknown {
                        reason: format!("ntfsresize failed: {}", stderr.trim()),
                    },
                    prerequisites: vec![],
                };
            }

            super::estimate(minimum(&stdout), None)
        }
        Err(e) => ResizeInfo {
            shrinkability: Shrinkability::MinUnknown {
                reason: format!("ntfsresize not available: {}", e),
            },
            prerequisites: vec!["Install ntfsprogs package".to_string()],
        },
    }
}

fn bytes(output: &str, prefix: &str) -> Result<u64> {
    let mut lines = output
        .lines()
        .filter_map(|line| line.trim().strip_prefix(prefix));
    let mut parts = lines
        .next()
        .context("Missing NTFS size")?
        .split_whitespace();
    let value = parts
        .next()
        .context("Missing NTFS byte count")?
        .parse::<u64>()?;
    ensure!(
        value > 0 && parts.next() == Some("bytes") && lines.next().is_none(),
        "Invalid NTFS size"
    );
    Ok(value)
}

fn minimum(output: &str) -> Result<u64> {
    let min = bytes(output, "You might resize at ")?;
    ensure!(
        min <= bytes(output, "Current volume size:")?,
        "Invalid NTFS minimum"
    );
    super::with_margin(min, 10)
}

pub(super) fn size(device: &str) -> Result<u64> {
    // Successful ntfsresize marks the volume for a Windows consistency check.
    // Only the read-only post-resize probe may inspect that dirty volume.
    bytes(
        &super::probe("ntfsresize", &["--info", "--force", device])?,
        "Current volume size:",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::dualboot::test_utils::TestDisk;

    #[test]
    fn test_parse_ntfs_min_size() {
        let output = "You might resize at 12345678 bytes";
        assert_eq!(bytes(output, "You might resize at ").unwrap(), 12345678);
        for bad in ["0 bytes", "5 MB (6 bytes)", "18446744073709551615 bytes"] {
            assert!(
                minimum(&format!(
                    "Current volume size: 18446744073709551615 bytes\nYou might resize at {bad}"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn test_get_ntfs_resize_info_e2e() {
        let disk = TestDisk::new(100);
        disk.format_ntfs();

        let info = get_ntfs_resize_info(disk.path_str());

        assert!(matches!(
            info.shrinkability,
            Shrinkability::Shrinkable { .. }
        ));
        assert_eq!(info.reason(), None);
    }
}
