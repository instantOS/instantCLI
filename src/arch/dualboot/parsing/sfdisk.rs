//! sfdisk JSON parsing for free space calculation

use crate::arch::dualboot::types::FreeRegion;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SfdiskOutput {
    pub partitiontable: SfdiskPartitionTable,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SfdiskPartitionTable {
    pub label: String,
    #[serde(rename = "table-length")]
    pub table_length: Option<usize>,
    pub id: Option<String>,
    pub unit: Option<String>,
    pub firstlba: Option<u64>,
    pub lastlba: Option<u64>,
    pub size: Option<u64>, // total sectors (may be present for MBR)
    pub sectorsize: u64,
    pub partitions: Option<Vec<SfdiskPartition>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SfdiskPartition {
    pub node: Option<String>,
    pub start: u64,
    pub size: u64,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub uuid: Option<String>,
}

impl SfdiskPartition {
    pub fn end(&self) -> Result<u64> {
        self.start
            .checked_add(self.size)
            .context("Partition end overflow")
    }
}

impl SfdiskPartitionTable {
    pub fn read(device: &str) -> Result<Self> {
        let output = Command::new("sfdisk")
            .args(["-J", device])
            .output()
            .context("Failed to run sfdisk -J")?;

        if !output.status.success() {
            anyhow::bail!(
                "sfdisk could not read {device}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }

        Ok(serde_json::from_slice::<SfdiskOutput>(&output.stdout)?.partitiontable)
    }

    pub fn entries(&self) -> &[SfdiskPartition] {
        self.partitions.as_deref().unwrap_or_default()
    }

    pub fn partition(&self, path: &str) -> Result<&SfdiskPartition> {
        let mut matched = self
            .entries()
            .iter()
            .filter(|p| p.node.as_deref() == Some(path));
        let part = matched.next().context("Partition missing from sfdisk")?;
        ensure!(matched.next().is_none(), "Ambiguous partition {path}");
        Ok(part)
    }

    pub fn free_regions(&self, disk_bytes: Option<u64>) -> Result<Vec<FreeRegion>> {
        let sector = self.sectorsize;
        ensure!(
            matches!(sector, 512 | 4096),
            "Unsupported logical sector size {sector}"
        );
        ensure!(
            self.unit.as_deref().is_none_or(|u| u == "sectors"),
            "Unknown partition units"
        );
        let mut parts: Vec<_> = self.entries().iter().collect();
        parts.sort_by_key(|p| p.start);
        let mut cursor = match self.label.as_str() {
            "gpt" => self.firstlba.context("Missing first usable GPT sector")?,
            "dos" => parts.first().map_or(1048576 / sector, |p| p.start),
            _ => anyhow::bail!("Unsupported partition table"),
        };
        let disk_end = disk_bytes.map(|n| n / sector);
        let end = if self.label == "gpt" {
            self.lastlba
                .and_then(|n| n.checked_add(1))
                .context("Invalid final GPT sector")?
        } else {
            self.size
                .or(disk_end)
                .or_else(|| parts.last()?.end().ok())
                .context("Unknown disk size")?
        };
        ensure!(
            cursor > 0
                && cursor <= end
                && end <= u64::MAX / sector
                && disk_end.is_none_or(|n| end <= n),
            "Invalid disk bounds"
        );
        let mut regions = Vec::new();
        let mut gap = |start, limit| {
            if limit - start >= 1048576 / sector {
                regions.push(FreeRegion {
                    start,
                    sectors: limit - start,
                    size_bytes: (limit - start) * sector,
                });
            }
        };
        for part in parts {
            let next = part.end()?;
            ensure!(
                part.size > 0 && part.start >= cursor && next <= end,
                "Invalid or overlapping partitions"
            );
            gap(cursor, part.start);
            cursor = next;
        }
        gap(cursor, end);
        Ok(regions)
    }

    pub fn adjacent(&self, device: &str, disk_bytes: u64) -> Result<Option<FreeRegion>> {
        let end = self.partition(device)?.end()?;
        Ok(self
            .free_regions(Some(disk_bytes))?
            .into_iter()
            .find(|r| r.start == end))
    }
}

pub fn get_free_regions(device: &str, disk_bytes: Option<u64>) -> Result<Vec<FreeRegion>> {
    SfdiskPartitionTable::read(device)?.free_regions(disk_bytes)
}

#[cfg(test)]
fn calculate_free_regions_from_json(
    json: &str,
    disk_bytes: Option<u64>,
) -> Result<Vec<FreeRegion>> {
    serde_json::from_str::<SfdiskOutput>(json)?
        .partitiontable
        .free_regions(disk_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_free_regions_simple_gap() {
        // 100 sectors total. Partition at 20-30.
        // Free: 0-19 (if firstlba=0), 31-100.
        // firstlba typically 34 or 2048 for GPT. Let's say 34.

        let json = r#"{
   "partitiontable": {
      "label": "gpt",
      "id": "A",
      "device": "test",
      "unit": "sectors",
      "firstlba": 34,
      "lastlba": 10000,
      "sectorsize": 512,
      "partitions": [
         {
            "node": "p1",
            "start": 5000,
            "size": 1000
         }
      ]
   }
}"#;
        // Gaps:
        // 1. 34 to 4999 (size 4966)
        // 2. 6000 to 10000 (size 4001)

        // Note: Our logic filters < 2048 sectors (1MB).
        // 4966 > 2048 -> Keep
        // 4001 > 2048 -> Keep

        let regions = calculate_free_regions_from_json(json, None).unwrap();
        assert_eq!(regions.len(), 2);

        assert_eq!(regions[0].start, 34);
        assert_eq!(regions[0].sectors, 4966);

        assert_eq!(regions[1].start, 6000);
        assert_eq!(regions[1].sectors, 4001);
    }

    #[test]
    fn test_calculate_free_regions_contiguous_user_scenario() {
        // User scenario:
        // 4GB free at start? (Assume existing partitions start late)
        // 5GB Linux
        // 2GB EFI
        // 26GB free at end

        // Let's model roughly in sectors (512b)
        // 1GB = 2,097,152 sectors
        // 4GB ~= 8,388,608 sectors

        // Case:
        // P1 Start: 8,388,608 + 2048 (offset). Size: 10,000,000
        // P2 Start: P1_End + 1. Size: 4,000,000
        // Disk End: Very large

        let json = r#"{
   "partitiontable": {
      "label": "gpt",
      "firstlba": 2048,
      "lastlba": 100000000,
      "sectorsize": 512,
      "partitions": [
         {
            "start": 10000000,
            "size": 10000000
         },
         {
            "start": 20000000,
            "size": 4000000
         }
      ]
   }
}"#;
        // Gaps:
        // 1. 2048 to 9,999,999. Size ~ 10M sectors (~5GB)
        // 2. 24,000,000 to 100,000,000. Size ~ 76M sectors (~38GB)

        let regions = calculate_free_regions_from_json(json, None).unwrap();

        assert_eq!(regions.len(), 2);
        assert_eq!(regions[0].start, 2048);
        assert!(regions[0].size_bytes > 4 * 1024 * 1024 * 1024); // > 4GB

        assert_eq!(regions[1].start, 24000000);
        assert!(regions[1].size_bytes > 20 * 1024 * 1024 * 1024); // > 20GB
    }

    #[test]
    fn test_calculate_free_regions_no_partitions() {
        // Empty partition table (e.g. freshly initialized GPT but no partitions)
        let json = r#"{
   "partitiontable": {
      "label": "gpt",
      "firstlba": 2048,
      "lastlba": 100000,
      "sectorsize": 512,
      "partitions": []
   }
}"#;
        let regions = calculate_free_regions_from_json(json, None).unwrap();
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].start, 2048);
        assert_eq!(regions[0].sectors, 100000 - 2048 + 1);
    }

    #[test]
    fn test_calculate_free_regions_missing_lba_fields_dos() {
        // DOS/MBR outputs do not include firstlba/lastlba; ensure we still parse without crashing.
        let json = r#"{
    "partitiontable": {
        "label": "dos",
        "device": "test",
        "unit": "sectors",
        "sectorsize": 512,
        "partitions": [
            {
                "start": 2048,
                "size": 4096
            }
        ]
    }
}"#;

        let regions = calculate_free_regions_from_json(json, None).unwrap();
        // With no reported disk end we cannot infer trailing free space; we just ensure parsing works.
        assert!(regions.is_empty());
    }

    #[test]
    fn test_calculate_free_regions_missing_lba_with_size() {
        // DOS/MBR with size field should infer disk end from size.
        let json = r#"{
    "partitiontable": {
        "label": "dos",
        "device": "test",
        "unit": "sectors",
        "size": 100000,
        "sectorsize": 512,
        "partitions": [
            {
                "start": 2048,
                "size": 4096
            }
        ]
    }
}"#;

        let regions = calculate_free_regions_from_json(json, None).unwrap();
        // Gap after the single partition to the end of disk.
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].start, 2048 + 4096); // partition end + 1
        assert_eq!(regions[0].sectors, 100000 - (2048 + 4096));
    }

    #[test]
    fn test_get_free_regions_e2e() {
        use crate::arch::dualboot::test_utils::{GPT_DUAL_BOOT_SCRIPT, TestDisk};

        // Create a 2GB disk image
        let disk = TestDisk::new(2048);
        disk.partition(GPT_DUAL_BOOT_SCRIPT);

        let regions = get_free_regions(disk.path_str(), Some(disk.size_mb * 1024 * 1024)).unwrap();

        // GPT_DUAL_BOOT_SCRIPT uses:
        // 100M EFI (starts at 2048)
        // 500M Linux
        // 1G Windows
        // Total partitioned: ~1.6G. There should be free space at the end.
        assert!(!regions.is_empty());
        let last_region = regions.last().unwrap();
        assert!(last_region.size_bytes > 300 * 1024 * 1024); // At least 300MB free at end
    }

    #[test]
    fn test_get_free_regions_mbr_e2e() {
        use crate::arch::dualboot::test_utils::{MBR_SCRIPT, TestDisk};

        let disk = TestDisk::new(1024); // 1GB disk
        disk.partition(MBR_SCRIPT);

        let regions = get_free_regions(disk.path_str(), Some(disk.size_mb * 1024 * 1024)).unwrap();

        // MBR_SCRIPT has 100M + 500M = 600M. Should have ~400M free.
        assert!(!regions.is_empty());
        let last_region = regions.last().unwrap();
        assert!(last_region.size_bytes > 350 * 1024 * 1024);
    }
}
