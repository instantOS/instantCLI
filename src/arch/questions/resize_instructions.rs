use crate::arch::dualboot::{
    ResizeStatus, ResizeVerifier, layout::Layout, parsing::SfdiskPartitionTable,
};
use crate::arch::engine::{
    DualBootResizeMethod, DualBootSize, DualBootTarget, FREE_SPACE_ANSWER, InstallContext,
    PartitionPath, StepId, StepOutcome, WizardStep,
};
use crate::common::blockdev::Filesystem;
use crate::common::format::format_size;
use crate::menu_utils::{ConfirmResult, FzfSelectable, FzfWrapper};
use crate::ui::nerd_font::NerdFont;
use anyhow::{Context, Result};
use colored::Colorize;

pub struct ResizeWorkflowStep;

#[async_trait::async_trait]
impl WizardStep for ResizeWorkflowStep {
    fn id(&self) -> StepId {
        StepId::DualBootInstructions
    }

    fn description(&self) -> Option<&str> {
        Some("Resize your partition for dual boot")
    }

    fn is_relevant(&self, context: &InstallContext) -> bool {
        let is_dualboot = context.partitioning_method()
            == Some(crate::arch::engine::PartitioningMethod::DualBoot);

        let needs_resize = context
            .get_answer(&StepId::DualBootPartition)
            .map(|s| s != FREE_SPACE_ANSWER)
            .unwrap_or(true);

        is_dualboot && needs_resize
    }

    fn depends_on(&self) -> &[StepId] {
        &[
            StepId::Disk,
            StepId::PartitioningMethod,
            StepId::DualBootPartition,
            StepId::DualBootSize,
        ]
    }

    fn validate(&self, _context: &InstallContext, answer: &str) -> Result<(), String> {
        DualBootResizeMethod::parse(answer)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn run(&self, context: &InstallContext) -> Result<StepOutcome> {
        let partition_path = context
            .get_answer(&StepId::DualBootPartition)
            .context("No partition selected")?;

        let size_str = context
            .get_answer(&StepId::DualBootSize)
            .context("No size selected")?;

        let desired_free_space_bytes = DualBootSize::parse(size_str)?;
        let new_linux_size_bytes = desired_free_space_bytes.bytes();
        let target = DualBootTarget::ResizeAutomatically {
            partition: PartitionPath::parse(partition_path)?,
            desired_free_space_bytes,
        };

        let disk_path = context.get_answer(&StepId::Disk).context("No disk")?;
        let disk_path_owned = disk_path.to_string();

        let (disk_info, table) = tokio::task::spawn_blocking(move || -> Result<_> {
            Ok((
                crate::arch::dualboot::detect_disk(&disk_path_owned)?.context("Disk not found")?,
                SfdiskPartitionTable::read(&disk_path_owned)?,
            ))
        })
        .await??;
        let partition = disk_info
            .partitions
            .iter()
            .find(|p| p.device == *partition_path)
            .context("Partition not found")?;

        let unknown = unknown_filesystem();
        let fs_type = partition
            .filesystem
            .as_ref()
            .map_or(&unknown, |f| &f.fs_type);

        if fs_type.as_str().eq_ignore_ascii_case("bitlocker") {
            return Ok(StepOutcome::revisit(
                StepId::DualBootPartition,
                "BitLocker encryption must be disabled in Windows before this partition can be resized.",
            ));
        }

        let resize_info = partition
            .resize_info
            .as_ref()
            .context("No resize info for partition")?;

        let plan = match Layout::build(&disk_info, &table, &target, 1) {
            Ok(plan) => plan,
            Err(error) => {
                return Ok(StepOutcome::revisit(
                    StepId::DualBootPartition,
                    format!("Cannot plan resize: {error:#}"),
                ));
            }
        };
        let Some(shrink) = plan.shrink else {
            // The requested gap already exists. Execution will check it again.
            return Ok(StepOutcome::Answer("confirmed".into()));
        };
        let original_size = partition.size_bytes;
        let target_size = shrink.bytes;
        let auto_resize = is_auto_resize_supported(fs_type).then(|| AutoResizeContext {
            prerequisites: resize_info.prerequisites.clone(),
            mount_point: partition.mount_point.clone(),
        });

        let ctx = ResizeFlowContext {
            disk_path,
            partition_path,
            fs_type,
            original_size,
            target_size,
            linux_size_bytes: new_linux_size_bytes,
            disk_info: &disk_info,
            table: &table,
            partition,
            auto_resize,
        };
        run_manual_resize_flow(ctx).await
    }
}

fn is_auto_resize_supported(fs_type: &Filesystem) -> bool {
    fs_type.shrink_support().is_supported()
}

/// Stand-in for a partition with no detectable filesystem. `shrink_support`
/// answers `Unsupported` for it, which is the right outcome: there is nothing
/// there to resize.
fn unknown_filesystem() -> Filesystem {
    Filesystem::parse("unknown")
}

#[derive(Clone)]
struct AutoResizeContext {
    prerequisites: Vec<String>,
    mount_point: Option<String>,
}

/// Context for resize flow operations
struct ResizeFlowContext<'a> {
    disk_path: &'a str,
    partition_path: &'a str,
    fs_type: &'a Filesystem,
    original_size: u64,
    target_size: u64,
    linux_size_bytes: u64,
    table: &'a SfdiskPartitionTable,
    disk_info: &'a crate::arch::dualboot::DiskInfo,
    partition: &'a crate::arch::dualboot::PartitionInfo,
    auto_resize: Option<AutoResizeContext>,
}

#[derive(Clone, Copy)]
enum ResizeAction {
    Automatic,
    ConfirmManual,
    OpenCfdisk,
    Back,
}

impl FzfSelectable for ResizeAction {
    fn fzf_display_text(&self) -> String {
        match self {
            Self::Automatic => format!("{} Let installer resize", NerdFont::Gear),
            Self::ConfirmManual => format!("{} I have resized the partition", NerdFont::Check),
            Self::OpenCfdisk => format!("{} Open cfdisk to verify/edit", NerdFont::HardDrive),
            Self::Back => format!("{} Go Back", NerdFont::ArrowLeft),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            Self::Automatic => "automatic",
            Self::ConfirmManual => "confirm_manual",
            Self::OpenCfdisk => "open_cfdisk",
            Self::Back => "back",
        }
        .to_string()
    }
}

fn confirm_auto_resize(
    partition_path: &str,
    fs_type: &Filesystem,
    original_size: u64,
    target_size: u64,
    new_linux_size_bytes: u64,
    prerequisites: &[String],
    mount_point: Option<&str>,
) -> Result<bool> {
    let mut message = format!(
        "{} Automatic Dual Boot Resize\n\n\
         Partition: {}\n\
         Filesystem: {}\n\
         Current size: {}\n\
         Target size: {}\n\
         Space to free: {}",
        NerdFont::Warning,
        partition_path,
        fs_type,
        format_size(original_size),
        format_size(target_size),
        format_size(new_linux_size_bytes)
    );

    if let Some(mount_point) = mount_point {
        message.push_str(&format!(
            "\nStatus: {} is mounted and will be unmounted.",
            mount_point
        ));
    }

    if !prerequisites.is_empty() {
        message.push_str("\n\nPrerequisites:");
        for prereq in prerequisites {
            message.push_str(&format!("\n- {}", prereq));
        }
    }

    message.push_str(
        "\n\nThe installer will shrink this partition and update the partition table. \
         Back up important data before proceeding.\n\nProceed with automatic resize?",
    );

    Ok(matches!(
        FzfWrapper::builder()
            .confirm(&message)
            .default_no()
            .confirm_dialog()?,
        ConfirmResult::Yes
    ))
}

async fn run_manual_resize_flow(ctx: ResizeFlowContext<'_>) -> Result<StepOutcome> {
    let verifier = ResizeVerifier::with_target(
        ctx.disk_info,
        ctx.table,
        ctx.partition,
        ctx.target_size,
        ctx.linux_size_bytes,
    )?;
    let mut last_status: Option<ResizeStatus> = None;

    let mut options = vec![
        ResizeAction::ConfirmManual,
        ResizeAction::OpenCfdisk,
        ResizeAction::Back,
    ];
    if ctx.auto_resize.is_some() {
        options.insert(0, ResizeAction::Automatic);
    }

    loop {
        let current = last_status
            .as_ref()
            .and_then(|s| s.current_partition_size)
            .unwrap_or(ctx.original_size);
        let mut full_message =
            build_instructions_message(ctx.partition_path, ctx.fs_type, current, ctx.target_size);

        if let Some(ref status) = last_status {
            full_message = format!("{}\n\n{}", build_status_banner(status), full_message);
        }

        let result = FzfWrapper::builder()
            .header(&full_message)
            .items(options.clone())
            .padded()
            .select_one()?;

        match result {
            crate::menu_utils::DialogOutcome::Submitted(action) => match action {
                ResizeAction::Automatic => {
                    if let Some(auto_resize) = ctx.auto_resize.as_ref()
                        && confirm_auto_resize(
                            ctx.partition_path,
                            ctx.fs_type,
                            ctx.original_size,
                            ctx.target_size,
                            ctx.original_size - ctx.target_size,
                            &auto_resize.prerequisites,
                            auto_resize.mount_point.as_deref(),
                        )?
                    {
                        return Ok(StepOutcome::Answer("auto".to_string()));
                    }
                }
                ResizeAction::OpenCfdisk => {
                    crate::common::terminal::run_tui_program("cfdisk", &[ctx.disk_path]).await?;
                    last_status = Some(verifier.check_async().await?);
                }
                ResizeAction::ConfirmManual => {
                    let status = verifier.check_async().await?;

                    if status.resize_detected {
                        return Ok(StepOutcome::Answer("confirmed".to_string()));
                    }

                    last_status = Some(status);
                }
                ResizeAction::Back => return Ok(StepOutcome::back()),
            },
            crate::menu_utils::DialogOutcome::Cancelled => return Ok(StepOutcome::Pause),
        }
    }
}

fn build_status_banner(status: &ResizeStatus) -> String {
    if status.resize_detected {
        status.message.green().to_string()
    } else {
        status.message.yellow().to_string()
    }
}

fn build_instructions_message(path: &str, fs: &Filesystem, current: u64, target: u64) -> String {
    let mut text = format!(
        "Manual resize of {path} ({fs})\nCurrent: {current} bytes. Target: {target} bytes.\nBack up your data first. Keep the partition start unchanged.\n"
    );
    if current <= target {
        text.push_str("Check the available space before proceeding.");
    } else if fs.matches_ntfs() {
        text.push_str(&format!("Use Windows Disk Management to shrink by {} MiB.\nAlternatively, on an unmounted volume, test with sudo ntfsresize --no-action --size {target} {path}, then run sudo ntfsresize --size {target} {path}.",(current-target).div_ceil(crate::arch::dualboot::MIB)));
    } else if fs.is_ext() {
        text.push_str(&format!("Unmount {path}, then run sudo e2fsck -f {path}.\nResize with sudo resize2fs {path} {}K.",target/1024));
    } else {
        text.push_str("Use a partition manager that supports this filesystem.");
    }
    text.push_str("\nOnly reduce the partition after verifying the filesystem fits. Never continue after a tool error.");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_preserve_fractional_gib_targets() {
        let target = 1025 * 1024 * 1024;
        let ntfs =
            build_instructions_message("/dev/vda1", &"ntfs".into(), target + 1024 * 1024, target);
        assert!(ntfs.contains("--size 1074790400 /dev/vda1"));
        let ext =
            build_instructions_message("/dev/vda1", &"ext4".into(), target + 1024 * 1024, target);
        assert!(ext.contains("1049600K"));
    }

    #[test]
    fn resize_workflow_validates_resize_method() {
        let context = InstallContext::new();
        assert!(ResizeWorkflowStep.validate(&context, "auto").is_ok());
        assert!(ResizeWorkflowStep.validate(&context, "confirmed").is_ok());
        assert!(ResizeWorkflowStep.validate(&context, "invalid").is_err());
    }
}
