use super::target::{MountLocation, PreparedTarget};
use super::{
    filesystem, partitions,
    util::{get_part_path, parse_partition_number},
};
use crate::arch::dualboot::layout::Layout;
use crate::arch::dualboot::{DualBootDisksKey, parsing::SfdiskPartitionTable as Table, resize};
use crate::arch::engine::{BootMode, DualBootTarget, FilesystemPlan, InstallContext};
use crate::arch::execution::CommandRunner;
use crate::common::blockdev::{Filesystem, ShrinkTool};
use anyhow::{Context, Result, ensure};
use std::process::Command;

/// Replace one disk's entry in the wizard's cache, leaving the rest alone.
///
/// The cache holds every disk so later steps can show the whole machine, but
/// only the disk being installed on can have changed. Re-reading all of them
/// would cost a `sfdisk` per disk to refresh a single entry.
fn refresh_cached_disk(context: &InstallContext, disk: &crate::arch::dualboot::DiskInfo) {
    let mut disks = match context.get::<DualBootDisksKey>() {
        Some(cached) => cached,
        // Nothing cached yet — the wizard seeds this from the disk picker, but
        // `ins arch exec` never runs the wizard, so detect the machine here and
        // leave later steps with the whole-machine view they expect.
        None => crate::arch::dualboot::detect_disks().unwrap_or_default(),
    };
    match disks.iter_mut().find(|entry| entry.device == disk.device) {
        Some(entry) => *entry = disk.clone(),
        None => disks.push(disk.clone()),
    }
    context.set::<DualBootDisksKey>(disks);
}

pub fn prepare_dualboot_disk(
    context: &InstallContext,
    filesystem: FilesystemPlan,
    target: &DualBootTarget,
    boot_mode: &BootMode,
    executor: &dyn CommandRunner,
    disk_path: &str,
    swap_size_gb: u64,
) -> Result<PreparedTarget> {
    let disk = crate::arch::dualboot::detect_disk(disk_path)?.context("Selected disk not found")?;
    let table = Table::read(disk_path)?;
    let plan = Layout::build(&disk, &table, target, swap_size_gb)?;
    let script = plan.script();
    println!(
        "Planned dual-boot partitions on {disk_path} ({}-byte sectors):\n{script}",
        table.sectorsize
    );
    let shrinking = plan.shrink.as_ref().map(|s| s.partition.device.as_str());
    for part in table.entries() {
        let path = part.node.as_deref().context("Missing partition name")?;
        check_kernel_partition(disk_path, path, &table)?;
        if Some(path) != shrinking && !executor.dry_run() {
            crate::arch::disks::probe_exclusive_access(path)
                .with_context(|| format!("{path} is busy"))?;
        }
    }

    if let DualBootTarget::ResizedManually { partition, .. } = target {
        let p = disk
            .partitions
            .iter()
            .find(|p| p.device == partition.as_str())
            .context("Manual resize partition missing")?;
        let tool=p.filesystem.as_ref().and_then(|fs|fs.fs_type.shrink_support().tool()).context("Cannot verify the manually resized filesystem. Review it before selecting existing free space.")?;
        resize::verify_fit(tool, &p.device, p.size_bytes, None)
            .context("Cannot verify manually resized filesystem")?;
    }
    if let Some(shrink) = &plan.shrink {
        execute_shrink(executor, disk_path, &table, &plan.resized, shrink)?;
    }
    if !executor.dry_run() {
        crate::arch::disks::probe_exclusive_access(disk_path).context("Disk still in use")?;
        ensure!(
            Table::read(disk_path)? == plan.resized,
            "Unexpected layout before creating partitions"
        );
    }
    executor.run_with_input(
        Command::new("sfdisk").args(["--append", disk_path]),
        &script,
    )?;
    let esp_needs_format = plan.esp.is_some();
    let (root_path, swap_path, esp_path) = if executor.dry_run() {
        // Placeholder names are only passed to the non-executing command logger.
        (
            "/dev/planned-root".into(),
            "/dev/planned-swap".into(),
            disk.find_reusable_esp()
                .map_or_else(|| "/dev/planned-esp".into(), |p| p.device.clone()),
        )
    } else {
        executor.run(Command::new("udevadm").arg("settle"))?;
        let after = Table::read(disk_path)?;
        plan.verify(&after, disk.size_bytes)?;
        for extent in plan.additions() {
            let path = extent.identify(&after)?;
            check_kernel_partition(disk_path, path, &after)?;
            crate::arch::disks::probe_exclusive_access(path)
                .context("New partition already in use")?;
        }
        let esp = match plan.esp {
            Some(p) => p.identify(&after)?.to_owned(),
            None => disk
                .find_reusable_esp()
                .context("Missing ESP")?
                .device
                .clone(),
        };
        (
            plan.root.identify(&after)?.to_owned(),
            plan.swap.identify(&after)?.to_owned(),
            esp,
        )
    };
    filesystem::format_root(filesystem, &root_path, executor)?;
    let boot_type = if esp_needs_format {
        partitions::format_boot(&esp_path, boot_mode, executor)?
    } else {
        println!("Reusing existing EFI partition: {esp_path}");
        match boot_mode {
            BootMode::UEFI64 | BootMode::UEFI32 => "vfat",
            BootMode::BIOS => "ext4",
        }
    };
    partitions::format_swap(&swap_path, executor)?;
    let mut target = PreparedTarget::new(root_path, filesystem, true, Some(swap_path), None);
    target.add_mount(MountLocation::Efi, esp_path, boot_type);
    if !executor.dry_run() {
        let refreshed = crate::arch::dualboot::detect_disk(disk_path)?
            .context("Disk disappeared after formatting")?;
        refresh_cached_disk(context, &refreshed);
    }
    Ok(target)
}

fn execute_shrink(
    executor: &dyn CommandRunner,
    disk_path: &str,
    table: &Table,
    resized_table: &Table,
    shrink: &crate::arch::dualboot::layout::Shrink<'_>,
) -> Result<()> {
    let partition = shrink.partition;
    let path = &partition.device;
    let number = parse_partition_number(disk_path, path)?;
    let fs = &partition
        .filesystem
        .as_ref()
        .context("No filesystem")?
        .fs_type;
    let tool = fs.shrink_support().tool().context("Unsupported resize")?;
    let mount = partition.mount_point.as_deref();
    let id = if tool == ShrinkTool::Btrfs {
        let (id, bytes) = resize::mounted_device(path, mount.context("Btrfs must be mounted")?)?;
        ensure!(
            bytes >= shrink.bytes && bytes <= partition.size_bytes,
            "Btrfs size inconsistent with planned shrink"
        );
        Some(id)
    } else {
        None
    };
    let commands = shrink_commands(fs, mount, path, shrink.bytes, id)?;
    if mount.is_none() && !executor.dry_run() {
        crate::arch::disks::probe_exclusive_access(path).context("Selected partition is in use")?;
    }
    ensure!(
        Table::read(disk_path)? == *table,
        "Partition table changed before resize"
    );
    for command in commands {
        match command {
            ShrinkCommand::Unmount(point) => executor.run(Command::new("umount").arg(point))?,
            ShrinkCommand::Run(program, args) => executor.run(Command::new(program).args(args))?,
        }
    }
    if !executor.dry_run() {
        crate::arch::disks::probe_exclusive_access(path)
            .context("Resized filesystem still in use")?;
        resize::verify_fit(tool, path, shrink.bytes, id)
            .context("Cannot verify filesystem size. Partition table left unchanged")?;
        check_kernel_partition(disk_path, path, table)?;
        ensure!(
            Table::read(disk_path)? == *table,
            "Partition table changed during resize"
        );
    }
    let resized = resized_table.partition(path)?;
    executor.run_with_input(
        Command::new("sfdisk").args(["-N", &number.to_string(), disk_path]),
        &format!("size={}\n", resized.size),
    )?;
    if !executor.dry_run() {
        executor.run(Command::new("udevadm").arg("settle"))?;
        check_kernel_partition(disk_path, path, resized_table)?;
    }

    Ok(())
}

/// Linux sysfs reports start and size in 512-byte units even on 4Kn disks.
/// Check the kernel view independently of sfdisk before using a device node.
fn check_kernel_partition(disk: &str, path: &str, table: &Table) -> Result<()> {
    let n = parse_partition_number(disk, path)?;
    ensure!(
        n > 0 && get_part_path(disk, n) == path,
        "Unexpected partition path {path}"
    );
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let meta = std::fs::metadata(path)?;
    ensure!(
        meta.file_type().is_block_device(),
        "Invalid block device {path}"
    );
    let sys = std::fs::canonicalize(format!(
        "/sys/dev/block/{}:{}",
        nix::libc::major(meta.rdev()),
        nix::libc::minor(meta.rdev())
    ))?;
    let parent = std::fs::canonicalize(
        std::path::Path::new("/sys/class/block")
            .join(disk.strip_prefix("/dev/").context("Invalid disk path")?),
    )?;
    ensure!(
        sys.parent() == Some(parent.as_path()),
        "Unexpected parent disk for {path}"
    );
    let read = |field: &str| -> Result<u64> {
        Ok(std::fs::read_to_string(sys.join(field))?.trim().parse()?)
    };
    let part = table.partition(path)?;
    ensure!(
        read("partition")? == u64::from(n)
            && read("start")?.checked_mul(512) == part.start.checked_mul(table.sectorsize)
            && read("size")?.checked_mul(512) == part.size.checked_mul(table.sectorsize),
        "Kernel geometry disagrees with partition table for {path}"
    );
    Ok(())
}

enum ShrinkCommand {
    Unmount(String),
    Run(&'static str, Vec<String>),
}

fn shrink_commands(
    filesystem: &Filesystem,
    mount_point: Option<&str>,
    partition_path: &str,
    target_size_bytes: u64,
    btrfs_id: Option<u64>,
) -> Result<Vec<ShrinkCommand>> {
    let support = filesystem.shrink_support();
    let Some(tool) = support.tool() else {
        anyhow::bail!("Filesystem {filesystem} cannot be resized automatically");
    };

    let mut commands = Vec::new();
    if support.requires_unmount()
        && let Some(point) = mount_point
    {
        commands.push(ShrinkCommand::Unmount(point.to_string()));
    }

    let mut run = |program: &'static str, args: Vec<String>| {
        commands.push(ShrinkCommand::Run(program, args));
    };
    match tool {
        ShrinkTool::NtfsResize => {
            run(
                "ntfsresize",
                vec![
                    "--no-action".into(),
                    "--size".into(),
                    target_size_bytes.to_string(),
                    partition_path.into(),
                ],
            );
            run(
                "ntfsresize",
                vec![
                    "--force".to_string(),
                    "--size".to_string(),
                    target_size_bytes.to_string(),
                    partition_path.to_string(),
                ],
            );
        }
        ShrinkTool::Resize2Fs => {
            run("e2fsck", vec!["-f".to_string(), partition_path.to_string()]);
            run(
                "resize2fs",
                vec![
                    partition_path.to_string(),
                    format!("{}K", target_size_bytes / 1024),
                ],
            );
        }

        ShrinkTool::Btrfs => {
            let point = mount_point.context("Btrfs can only be resized while mounted")?;
            let id = btrfs_id.context("Missing Btrfs device ID")?;
            run(
                "btrfs",
                vec![
                    "filesystem".into(),
                    "resize".into(),
                    format!("{id}:{target_size_bytes}"),
                    point.into(),
                ],
            );
            commands.push(ShrinkCommand::Unmount(point.into()));
        }
    }
    Ok(commands)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::dualboot::PartitionTableType;

    /// The commands a shrink would run, rendered for assertion.
    fn plan(fs: &str, mount_point: Option<&str>) -> Result<String> {
        let commands = shrink_commands(
            &fs.into(),
            mount_point,
            "/dev/vda1",
            512 * 1024 * 1024,
            Some(7),
        )?;
        Ok(commands
            .iter()
            .map(|command| match command {
                ShrinkCommand::Unmount(point) => format!("umount {point}"),
                ShrinkCommand::Run(program, args) => {
                    format!("{program} {}", args.join(" "))
                }
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    #[test]
    fn btrfs_uses_absolute_member_size_then_unmounts() {
        let commands = plan("btrfs", Some("/mnt/dualboot")).unwrap();
        assert_eq!(
            commands,
            "btrfs filesystem resize 7:536870912 /mnt/dualboot\numount /mnt/dualboot"
        );
    }

    #[test]
    fn btrfs_needs_a_mount_point_to_shrink() {
        let error = plan("btrfs", None).unwrap_err().to_string();
        assert!(error.contains("only be resized while mounted"), "{error}");
    }

    #[test]
    fn ext_is_unmounted_then_checked_then_resized() {
        let commands = plan("ext4", Some("/mnt/dualboot")).unwrap();
        assert_eq!(
            commands,
            "umount /mnt/dualboot\ne2fsck -f /dev/vda1\nresize2fs /dev/vda1 524288K"
        );
    }

    #[test]
    fn ntfs_uses_ntfsresize_and_never_the_ext_tools() {
        let commands = plan("ntfs", Some("/mnt/dualboot")).unwrap();
        assert!(commands.contains("ntfsresize --force --size"), "{commands}");
        assert!(!commands.contains("e2fsck"), "{commands}");
        assert!(!commands.contains("resize2fs"), "{commands}");
    }

    /// A disk entry for cache tests.
    fn cache_disk(path: &str, size: u64) -> crate::arch::dualboot::DiskInfo {
        crate::arch::dualboot::DiskInfo {
            device: path.to_string(),
            size_bytes: size,
            partition_table: PartitionTableType::GPT,
            partitions: Vec::new(),
            max_contiguous_free_space_bytes: Ok(0),
        }
    }

    #[test]
    fn refreshing_one_disk_leaves_the_rest_of_the_cache_alone() {
        // The cache holds every disk so later steps can show the whole machine.
        // Only the disk being installed on can have changed, so a refresh must
        // replace one entry rather than re-reading every disk.
        let context = InstallContext::new();
        context.set::<DualBootDisksKey>(vec![
            cache_disk("/dev/vda", 100),
            cache_disk("/dev/vdb", 200),
        ]);

        refresh_cached_disk(&context, &cache_disk("/dev/vda", 999));

        let cached = context.get::<DualBootDisksKey>().unwrap();
        assert_eq!(cached.len(), 2, "no disk is added or dropped");
        assert_eq!(cached[0].size_bytes, 999, "the refreshed disk is updated");
        assert_eq!(
            cached[1].size_bytes, 200,
            "an unrelated disk must be left exactly as it was"
        );
    }

    #[test]
    fn xfs_and_the_unknown_have_no_commands_at_all() {
        for name in ["xfs", "vfat", "zfs", "unknown"] {
            let error = plan(name, Some("/mnt/dualboot")).unwrap_err().to_string();
            assert!(
                error.contains("cannot be resized automatically"),
                "{name}: {error}"
            );
        }
    }
}
