use std::{io, path::Path};

use async_trait::async_trait;
use tokio::{fs, process::Command};

use super::{CheckStatus, DoctorCheck, is_container};
use crate::common::distro::OperatingSystem;

#[derive(Default)]
pub struct KernelRebootCheck;

#[async_trait]
impl DoctorCheck for KernelRebootCheck {
    fn name(&self) -> &'static str {
        "Kernel Reboot"
    }

    fn id(&self) -> &'static str {
        "kernel-reboot"
    }

    async fn execute(&self) -> CheckStatus {
        let os = OperatingSystem::detect();
        if !os.in_family(&OperatingSystem::Arch) || os.is_immutable() {
            return CheckStatus::Skipped("Requires a mutable Arch-based system".into());
        }

        if crate::arch::execution::is_chroot() || crate::arch::bootstrap::is_environment() {
            return CheckStatus::Skipped("Running in a chroot or installer environment".into());
        }

        if is_container()
            || Command::new("systemd-detect-virt")
                .args(["--container", "--quiet"])
                .output()
                .await
                .is_ok_and(|output| output.status.success())
        {
            return CheckStatus::Skipped("Running in a container".into());
        }

        let release = match fs::read_to_string("/proc/sys/kernel/osrelease").await {
            Ok(release) if !release.trim().is_empty() => release,
            Ok(_) => return CheckStatus::Skipped("Running kernel release is empty".into()),
            Err(error) => {
                return CheckStatus::Skipped(format!(
                    "Could not read running kernel release: {error}"
                ));
            }
        };

        match kernel_reboot_status(Path::new("/usr/lib/modules"), release.trim()).await {
            Ok(status) => status,
            Err(error) => {
                CheckStatus::Skipped(format!("Could not inspect kernel modules: {error}"))
            }
        }
    }
}

async fn kernel_reboot_status(modules: &Path, release: &str) -> io::Result<CheckStatus> {
    // A leftover directory can contain headers or DKMS files without a usable module index.
    if fs::try_exists(modules.join(release).join("modules.dep.bin")).await? {
        return Ok(CheckStatus::Pass(format!(
            "Module index is present for running kernel {release}"
        )));
    }

    let mut entries = fs::read_dir(modules).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_name() == release || !entry.file_type().await?.is_dir() {
            continue;
        }

        let path = entry.path();
        // Arch kernel packages install pkgbase and vmlinuz together in their module tree.
        if fs::try_exists(path.join("pkgbase")).await?
            && fs::try_exists(path.join("vmlinuz")).await?
            && fs::try_exists(path.join("modules.dep.bin")).await?
        {
            return Ok(CheckStatus::Warning {
                message: format!(
                    "Running kernel {release} is missing its module index. Reboot into an installed kernel to restore module loading."
                ),
                fixable: false,
            });
        }
    }

    Ok(CheckStatus::Skipped(format!(
        "Running kernel {release} is missing its module index, and no other packaged kernel with a module index was found"
    )))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use anyhow::Result;

    use super::{CheckStatus, kernel_reboot_status};

    #[tokio::test]
    async fn only_warns_if_the_running_kernel_lacks_its_index() -> Result<()> {
        let modules = tempfile::tempdir()?;
        let running = modules.path().join("7.3.6-arch1-1");
        let installed = modules.path().join("7.3.7-arch1-1");
        fs::create_dir(&running)?;
        fs::create_dir(&installed)?;
        for file in ["pkgbase", "vmlinuz", "modules.dep.bin"] {
            fs::write(installed.join(file), "")?;
        }

        let running_index = running.join("modules.dep.bin");
        fs::write(&running_index, "")?;
        let status = kernel_reboot_status(modules.path(), "7.3.6-arch1-1").await?;
        assert!(matches!(status, CheckStatus::Pass(_)));

        // A leftover directory for the running kernel should not hide the warning.
        fs::remove_file(running_index)?;
        let status = kernel_reboot_status(modules.path(), "7.3.6-arch1-1").await?;
        assert!(matches!(
            status,
            CheckStatus::Warning { fixable: false, .. }
        ));
        Ok(())
    }

    #[tokio::test]
    async fn skips_when_only_kernel_headers_are_present() -> Result<()> {
        let modules = tempfile::tempdir()?;
        fs::create_dir_all(modules.path().join("7.3.7-arch1-1/build"))?;

        let status = kernel_reboot_status(modules.path(), "7.3.6-arch1-1").await?;
        assert!(matches!(status, CheckStatus::Skipped(_)));
        Ok(())
    }
}
