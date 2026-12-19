//! Recheck a manual resize against the geometry selected in the wizard.
use crate::arch::dualboot::{
    DiskInfo, PartitionInfo, detect_disk, parsing::SfdiskPartitionTable as Table,
};
use anyhow::{Context, Result};

#[derive(Debug)]
pub struct ResizeStatus {
    pub resize_detected: bool,
    pub current_partition_size: Option<u64>,
    pub message: String,
}

#[derive(Clone)]
pub struct ResizeVerifier {
    disk: String,
    path: String,
    original: Table,
    target: u64,
    requested: u64,
}

impl ResizeVerifier {
    pub fn with_target(
        disk: &DiskInfo,
        table: &Table,
        partition: &PartitionInfo,
        target: u64,
        requested: u64,
    ) -> Result<Self> {
        table.partition(&partition.device)?;
        Ok(Self {
            disk: disk.device.clone(),
            path: partition.device.clone(),
            original: table.clone(),
            target,
            requested,
        })
    }

    fn check(&self) -> Result<ResizeStatus> {
        let disk = detect_disk(&self.disk)?.context("Selected disk disappeared")?;
        let table = Table::read(&self.disk)?;
        self.evaluate(&disk, &table)
    }

    pub(in crate::arch::dualboot) fn evaluate(
        &self,
        disk: &DiskInfo,
        table: &Table,
    ) -> Result<ResizeStatus> {
        let current = disk
            .partitions
            .iter()
            .find(|p| p.device == self.path)
            .map(|p| p.size_bytes);
        let mut status = ResizeStatus {
            current_partition_size: current,
            resize_detected: false,
            message: "Selected partition or adjacent space does not match the resize plan.".into(),
        };
        let Some(bytes) = current else {
            return Ok(status);
        };
        let before = self.original.partition(&self.path)?;
        let after = table.partition(&self.path)?;
        if self.original.id == table.id
            && self.original.sectorsize == table.sectorsize
            && before.uuid == after.uuid
            && before.start == after.start
            && before.kind == after.kind
            && after.size < before.size
            && after.size.checked_mul(table.sectorsize) == Some(bytes)
            && bytes <= self.target
            && table
                .adjacent(&self.path, disk.size_bytes)?
                .is_some_and(|gap| gap.size_bytes >= self.requested.max(disk.minimum_linux_space()))
        {
            status.resize_detected = true;
            status.message = "Partition resized and requested adjacent space verified.".into();
        }
        Ok(status)
    }

    pub async fn check_async(&self) -> Result<ResizeStatus> {
        let verifier = self.clone();
        tokio::task::spawn_blocking(move || verifier.check()).await?
    }
}
