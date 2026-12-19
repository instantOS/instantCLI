//! Plan the entire operation against a copy of the partition table before
//! launching a filesystem tool. All offsets and lengths here are logical sectors.
use crate::arch::dualboot::parsing::SfdiskPartitionTable as Table;
use crate::arch::dualboot::{DiskInfo, GIB, MIN_ESP_SIZE, MIN_LINUX_SIZE, PartitionInfo};
use crate::arch::engine::DualBootTarget;
use anyhow::{Context, Result, ensure};

#[derive(Debug, Clone, Copy)]
pub(in crate::arch) struct Extent {
    pub start: u64,
    pub sectors: u64,
    pub kind: &'static str,
}

impl Extent {
    pub fn identify<'a>(&self, table: &'a Table) -> Result<&'a str> {
        let mut matches = table.entries().iter().filter(|p| {
            p.start == self.start
                && p.size == self.sectors
                && p.kind
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case(self.kind))
        });
        let node = matches
            .next()
            .and_then(|p| p.node.as_deref())
            .context("Planned partition not found by start, length and type")?;
        ensure!(
            matches.next().is_none(),
            "Ambiguous partition at sector {}",
            self.start
        );
        Ok(node)
    }
}

pub(in crate::arch) struct Shrink<'a> {
    pub partition: &'a PartitionInfo,
    pub bytes: u64,
}

pub(in crate::arch) struct Layout<'a> {
    pub shrink: Option<Shrink<'a>>,
    pub resized: Table,
    pub esp: Option<Extent>,
    pub swap: Extent,
    pub root: Extent,
}

impl<'a> Layout<'a> {
    pub fn build(
        disk: &'a DiskInfo,
        table: &Table,
        target: &DualBootTarget,
        swap_gib: u64,
    ) -> Result<Self> {
        let regions = table.free_regions(Some(disk.size_bytes))?;
        let sector = table.sectorsize;
        ensure!(
            disk.size_bytes.is_multiple_of(sector),
            "Disk size is not a whole number of sectors"
        );
        ensure!(
            matches!(
                (&disk.partition_table, table.label.as_str()),
                (super::PartitionTableType::GPT, "gpt") | (super::PartitionTableType::MBR, "dos")
            ),
            "Partition table type changed"
        );
        ensure!(
            table.unit.as_deref() == Some("sectors") && table.id.is_some(),
            "Missing partition table identity or units"
        );
        ensure!(
            table.entries().len() == disk.partitions.len(),
            "Partition lists disagree"
        );
        for p in &disk.partitions {
            ensure!(
                table.partition(&p.device)?.size * sector == p.size_bytes,
                "Partition size changed for {}",
                p.device
            );
        }
        let new_esp = disk.find_reusable_esp().is_none();
        let count = 2 + usize::from(new_esp);
        let gpt = table.label == "gpt";
        let slots = if gpt {
            table.table_length.unwrap_or(128)
        } else {
            4
        };
        ensure!(
            table.entries().len() + count <= slots,
            "Insufficient partition table slots"
        );
        let mut resized = table.clone();
        let mut shrink = None;
        let region = match target {
            DualBootTarget::ExistingFreeSpace => regions
                .into_iter()
                .max_by_key(|r| r.sectors)
                .context("No free region")?,
            DualBootTarget::ResizedManually {
                partition,
                desired_free_space_bytes,
            } => {
                let gap = table
                    .adjacent(partition.as_str(), disk.size_bytes)?
                    .context("No free space immediately after selected partition")?;
                ensure!(
                    desired_free_space_bytes.is_none_or(|size| gap.size_bytes >= size.bytes()),
                    "Manual resize left less space than requested"
                );
                gap
            }
            DualBootTarget::ResizeAutomatically {
                partition,
                desired_free_space_bytes,
            } => {
                let name = partition.as_str();
                let p = disk
                    .partitions
                    .iter()
                    .find(|p| p.device == name)
                    .context("Unknown resize partition")?;
                let requested = desired_free_space_bytes.bytes();
                ensure!(
                    requested >= disk.minimum_linux_space() && requested <= p.resize_capacity(),
                    "Requested space outside safe resize range for {name}"
                );
                let existing = table
                    .adjacent(name, disk.size_bytes)?
                    .map_or(0, |r| r.size_bytes);
                if requested > existing {
                    let bytes = p.resize_target(requested - existing)?;
                    ensure!(bytes.is_multiple_of(sector), "Unaligned resize target");
                    let part = resized
                        .partitions
                        .iter_mut()
                        .flatten()
                        .find(|entry| entry.node.as_deref() == Some(name))
                        .context("Missing resize partition")?;
                    part.size = bytes / sector;
                    shrink = Some(Shrink {
                        partition: p,
                        bytes,
                    });
                }
                let gap = resized
                    .adjacent(name, disk.size_bytes)?
                    .context("Resize would not create adjacent free space")?;
                ensure!(
                    gap.size_bytes >= requested,
                    "Planned gap smaller than requested"
                );
                gap
            }
        };
        ensure!(
            region.size_bytes >= disk.minimum_linux_space(),
            "Insufficient contiguous space for root, swap and boot partitions"
        );
        let mut start = region.start;
        let esp = if new_esp {
            let sectors = MIN_ESP_SIZE.div_ceil(sector);
            let extent = Extent {
                start,
                sectors,
                kind: if gpt {
                    "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"
                } else {
                    "ef"
                },
            };
            start += sectors;
            Some(extent)
        } else {
            None
        };
        let end = region.start + region.sectors;
        let available = (end - start) * sector;
        let cap = (available / 3).min(available - MIN_LINUX_SIZE) / GIB;
        let swap_bytes = swap_gib.min(cap) * GIB;
        ensure!(swap_bytes >= GIB, "No space for swap");
        let swap = Extent {
            start,
            sectors: swap_bytes / sector,
            kind: if gpt {
                "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F"
            } else {
                "82"
            },
        };
        start += swap.sectors;
        let root = Extent {
            start,
            sectors: end - start,
            kind: if gpt {
                "0FC63DAF-8483-4772-8E79-3D69D8477DE4"
            } else {
                "83"
            },
        };
        ensure!(
            root.sectors * sector >= MIN_LINUX_SIZE,
            "Root below minimum size"
        );
        Ok(Self {
            shrink,
            resized,
            esp,
            swap,
            root,
        })
    }

    pub fn additions(&self) -> impl Iterator<Item = Extent> {
        self.esp.into_iter().chain([self.swap, self.root])
    }

    pub fn script(&self) -> String {
        self.additions()
            .map(|p| format!("start={}, size={}, type={}\n", p.start, p.sectors, p.kind))
            .collect()
    }

    pub fn verify(&self, after: &Table, disk_bytes: u64) -> Result<()> {
        after.free_regions(Some(disk_bytes))?;
        let before = &self.resized;
        ensure!(
            before.id == after.id
                && before.label == after.label
                && before.sectorsize == after.sectorsize
                && before.entries().len() + self.additions().count() == after.entries().len(),
            "Unexpected partition table change"
        );
        for old in before.entries() {
            ensure!(
                after.partition(old.node.as_deref().context("Missing partition name")?)? == old,
                "Existing partition changed unexpectedly"
            );
        }
        for extent in self.additions() {
            let node = extent.identify(after)?;
            after.partition(node)?;
            ensure!(
                !before
                    .entries()
                    .iter()
                    .any(|old| old.node.as_deref() == Some(node)),
                "Refusing to format an existing partition"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::dualboot::{FilesystemInfo, PartitionTableType, ResizeInfo, Shrinkability};
    use crate::arch::engine::{DualBootSize, PartitionPath};
    use serde_json::json;

    fn fixture(sector: u64) -> (DiskInfo, Table) {
        let start = 1048576 / sector;
        let size = 100 * GIB;
        let disk = DiskInfo {
            device: "/dev/vda".into(),
            size_bytes: size + 2 * 1048576,
            partition_table: PartitionTableType::GPT,
            max_contiguous_free_space_bytes: Ok(0),
            partitions: vec![PartitionInfo {
                device: "/dev/vda1".into(),
                size_bytes: size,
                filesystem: Some(FilesystemInfo {
                    fs_type: "ext4".into(),
                    uuid: None,
                    label: None,
                }),
                detected_os: None,
                resize_info: Some(ResizeInfo {
                    shrinkability: Shrinkability::Shrinkable {
                        min_size_bytes: 10 * GIB,
                    },
                    prerequisites: vec![],
                }),
                mount_point: None,
                is_efi: false,
                partition_type: None,
            }],
        };
        let table = serde_json::from_value(json!({
            "label":"gpt","id":"abc","unit":"sectors",
            "firstlba":start,"lastlba":start+size/sector-1,"sectorsize":sector,
            "partitions":[{"node":"/dev/vda1","start":start,"size":size/sector}]
        }))
        .unwrap();
        (disk, table)
    }

    fn auto(bytes: u64) -> DualBootTarget {
        DualBootTarget::ResizeAutomatically {
            partition: PartitionPath::parse("/dev/vda1").unwrap(),
            desired_free_space_bytes: DualBootSize::parse(&bytes.to_string()).unwrap(),
        }
    }

    #[test]
    fn exact_minimum_accounts_for_esp_and_swap_on_both_sector_sizes() {
        for sector in [512, 4096] {
            let (disk, table) = fixture(sector);
            let min = disk.minimum_linux_space();
            assert!(Layout::build(&disk, &table, &auto(min - 1), 4).is_err());
            let plan = Layout::build(&disk, &table, &auto(min), u64::MAX).unwrap();
            assert_eq!(plan.esp.unwrap().sectors * sector, MIN_ESP_SIZE);
            assert_eq!(plan.swap.sectors * sector, GIB);
            assert_eq!(plan.root.sectors * sector, MIN_LINUX_SIZE);
            assert_eq!(
                plan.root.start + plan.root.sectors,
                table.lastlba.unwrap() + 1
            );
        }
    }

    #[test]
    fn rejects_invalid_geometry_or_unsafe_minimum() {
        let (mut disk, mut table) = fixture(512);
        let target = auto(40 * GIB);
        for size in [0, u64::MAX, 60 * GIB + 1] {
            disk.partitions[0]
                .resize_info
                .as_mut()
                .unwrap()
                .shrinkability = Shrinkability::Shrinkable {
                min_size_bytes: size,
            };
            assert!(Layout::build(&disk, &table, &target, 4).is_err());
        }
        table.sectorsize = 0;
        assert!(table.free_regions(None).is_err());
        table.sectorsize = 512;
        table.partitions.as_mut().unwrap()[0].size = u64::MAX;
        assert!(table.free_regions(None).is_err());
    }

    #[test]
    fn verifies_partition_identity_without_guessing_by_size() {
        let (disk, table) = fixture(4096);
        let plan = Layout::build(&disk, &table, &auto(50 * GIB), 4).unwrap();
        let mut after = plan.resized.clone();
        for (i, p) in plan.additions().enumerate() {
            let entry = serde_json::from_value(json!({
                "node":format!("/dev/vda{}",i+2),"type":p.kind,"start":p.start,"size":p.sectors
            }))
            .unwrap();
            after.partitions.as_mut().unwrap().push(entry);
        }
        plan.verify(&after, disk.size_bytes).unwrap();
        after.partitions.as_mut().unwrap()[2].kind = Some(plan.root.kind.into());
        assert!(plan.verify(&after, disk.size_bytes).is_err());
    }

    #[test]
    fn manual_check_rejects_missing_partial_or_replaced_partitions() -> Result<()> {
        let (mut disk, mut table) = fixture(512);
        let verifier = crate::arch::dualboot::ResizeVerifier::with_target(
            &disk,
            &table,
            &disk.partitions[0],
            60 * GIB,
            40 * GIB,
        )?;
        for (size, ready) in [(100, false), (99, false), (60, true)] {
            disk.partitions[0].size_bytes = size * GIB;
            table.partitions.as_mut().unwrap()[0].size = size * GIB / 512;
            assert_eq!(verifier.evaluate(&disk, &table)?.resize_detected, ready);
        }
        table.partitions.as_mut().unwrap()[0].uuid = Some("different".into());
        assert!(!verifier.evaluate(&disk, &table)?.resize_detected);
        disk.partitions.clear();
        assert!(!verifier.evaluate(&disk, &table)?.resize_detected);
        Ok(())
    }

    #[test]
    fn manual_resize_requires_requested_adjacent_space() {
        let (mut disk, mut table) = fixture(512);
        let target = DualBootTarget::ResizedManually {
            partition: PartitionPath::parse("/dev/vda1").unwrap(),
            desired_free_space_bytes: Some(DualBootSize::parse(&(40 * GIB).to_string()).unwrap()),
        };
        for (freed, ok) in [(0, false), (35, false), (40, true)] {
            disk.partitions[0].size_bytes = (100 - freed) * GIB;
            table.partitions.as_mut().unwrap()[0].size = disk.partitions[0].size_bytes / 512;
            assert_eq!(Layout::build(&disk, &table, &target, 4).is_ok(), ok);
        }
    }

    #[test]
    fn real_sfdisk_accepts_the_planned_layout() -> Result<()> {
        use crate::arch::dualboot::test_utils::TestDisk;
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        for label in ["gpt", "dos"] {
            let image = TestDisk::new(48 * 1024);
            image.partition(&format!("label: {label}\nsize=1G,type=L\n"));
            let table = Table::read(image.path_str())?;
            let (mut disk, _) = fixture(512);
            disk.size_bytes = 48 * GIB;
            disk.partition_table = if label == "gpt" {
                PartitionTableType::GPT
            } else {
                PartitionTableType::MBR
            };
            disk.partitions[0].device = table.entries()[0].node.clone().unwrap();
            disk.partitions[0].size_bytes = GIB;
            let plan = Layout::build(&disk, &table, &DualBootTarget::ExistingFreeSpace, 4)?;
            let mut child = Command::new("sfdisk")
                .args(["--quiet", "--append", image.path_str()])
                .stdin(Stdio::piped())
                .spawn()?;
            child
                .stdin
                .take()
                .context("Missing sfdisk stdin")?
                .write_all(plan.script().as_bytes())?;
            ensure!(child.wait()?.success(), "sfdisk rejected the plan");
            plan.verify(&Table::read(image.path_str())?, disk.size_bytes)?;
        }
        Ok(())
    }
}
