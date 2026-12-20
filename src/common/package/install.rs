//! Package installation backends for each package manager.

use anyhow::{Context, Result};
use duct::cmd;

use super::PackageManager;
use super::batch::PackageToInstall;
use super::manager::detect_aur_helper;
use super::transaction::run_package_command;

/// Install packages using the specified package manager.
pub fn install_packages(manager: PackageManager, packages: &[PackageToInstall]) -> Result<()> {
    if packages.is_empty() {
        return Ok(());
    }

    let package_args: Vec<String> = packages
        .iter()
        .map(|p| p.package_def.install_arg().into_owned())
        .collect();
    let package_args: Vec<&str> = package_args.iter().map(String::as_str).collect();

    install_package_names(manager, &package_args)
}

/// Install packages by name using the specified package manager.
///
/// This is a simpler interface for interactive UIs that work with raw package names
/// rather than `PackageToInstall` structs.
pub fn install_package_names(manager: PackageManager, packages: &[&str]) -> Result<()> {
    if packages.is_empty() {
        return Ok(());
    }

    match manager {
        // Bootstrap the throwaway ISO before any interactive UI needs fzf.
        PackageManager::Pacman if crate::common::distro::is_live_iso() => {
            crate::arch::execution::pacman::Pacman::current()?.install_live_dependencies(
                packages,
                crate::arch::offline::mode(),
                &crate::arch::execution::CommandExecutor::new(false, None),
            )
        }
        // Special case: Flatpak needs Flathub setup
        PackageManager::Flatpak => {
            if !is_flathub_configured() {
                setup_flathub()?;
            }
            install_generic(manager, packages)
        }

        // Special case: AUR needs helper detection
        PackageManager::Aur => {
            let helper = detect_aur_helper()
                .ok_or_else(|| anyhow::anyhow!("No AUR helper found (install yay, paru, etc.)"))?;
            install_aur_with_helper(helper, packages)
        }

        // Special case: Cargo installs one package at a time
        PackageManager::Cargo => {
            for package in packages {
                run_package_command(PackageManager::Cargo, "cargo", &["install", package])
                    .with_context(|| format!("Failed to install {} with cargo", package))?;
            }
            Ok(())
        }

        // Special case: Mise installs and activates tools in the global config.
        // Resolve the mise binary explicitly because Steam-launched INS often
        // has a minimal PATH without ~/.local/bin.
        PackageManager::Mise => {
            let mise = super::manager::mise_binary()
                .ok_or_else(|| anyhow::anyhow!("mise is not installed"))?;
            let mise = mise.to_string_lossy().into_owned();
            let mut args = vec!["use", "-g"];
            args.extend_from_slice(packages);
            run_package_command(PackageManager::Mise, &mise, &args)
                .with_context(|| "Failed to install packages with Mise".to_string())?;
            Ok(())
        }

        // All other package managers use the generic pattern
        _ => install_generic(manager, packages),
    }
}

/// Generic install function for package managers with standard command patterns.
///
/// This handles all package managers that follow the pattern:
/// `<program> <base_args> <package1> <package2> ...`
fn install_generic(manager: PackageManager, packages: &[&str]) -> Result<()> {
    let (program, base_args) = manager.install_command();
    let mut args: Vec<&str> = base_args.to_vec();
    args.extend(packages);

    run_package_command(manager, program, &args)
        .with_context(|| format!("Failed to install packages with {}", manager.display_name()))?;

    Ok(())
}

/// Install packages from AUR using a specific helper (yay, paru, etc.).
fn install_aur_with_helper(helper: &str, packages: &[&str]) -> Result<()> {
    let (_default_helper, base_args) = PackageManager::Aur.install_command();
    let mut args: Vec<&str> = base_args.to_vec();
    args.extend(packages);

    run_package_command(PackageManager::Aur, helper, &args)
        .with_context(|| format!("Failed to install packages with {}", helper))?;

    Ok(())
}

fn is_flathub_configured() -> bool {
    cmd!("flatpak", "remotes", "--columns=name")
        .read()
        .map(|output| flathub_remote_listed(&output))
        .unwrap_or(false)
}

/// Whether `flatpak remotes --columns=name` output lists the flathub remote.
fn flathub_remote_listed(output: &str) -> bool {
    output.lines().any(|line| line.trim() == "flathub")
}

fn setup_flathub() -> Result<()> {
    cmd!(
        "flatpak",
        "remote-add",
        "--if-not-exists",
        "flathub",
        "https://flathub.org/repo/flathub.flatpakrepo"
    )
    .run()
    .context("Failed to add Flathub remote")?;

    Ok(())
}

/// Uninstall packages using the specified package manager.
pub fn uninstall_packages(manager: PackageManager, packages: &[&str]) -> Result<()> {
    if packages.is_empty() {
        return Ok(());
    }

    match manager {
        // Special case: AUR needs helper detection
        PackageManager::Aur => {
            let helper = detect_aur_helper()
                .ok_or_else(|| anyhow::anyhow!("No AUR helper found (install yay, paru, etc.)"))?;
            uninstall_aur_with_helper(helper, packages)
        }

        PackageManager::Mise => {
            let mise = super::manager::mise_binary()
                .ok_or_else(|| anyhow::anyhow!("mise is not installed"))?;
            let mise = mise.to_string_lossy().into_owned();
            let mut args = vec!["unuse", "-g"];
            args.extend_from_slice(packages);
            run_package_command(PackageManager::Mise, &mise, &args)
                .with_context(|| "Failed to uninstall packages with Mise".to_string())?;
            Ok(())
        }

        // All other package managers use the generic pattern (including Cargo)
        _ => uninstall_generic(manager, packages),
    }
}

/// Generic uninstall function for package managers with standard command patterns.
///
/// This handles all package managers that follow the pattern:
/// `<program> <base_args> <package1> <package2> ...`
fn uninstall_generic(manager: PackageManager, packages: &[&str]) -> Result<()> {
    let (program, base_args) = manager.uninstall_command();
    let mut args: Vec<&str> = base_args.to_vec();
    args.extend(packages);

    run_package_command(manager, program, &args).with_context(|| {
        format!(
            "Failed to uninstall packages with {}",
            manager.display_name()
        )
    })?;

    Ok(())
}

/// Uninstall packages from AUR using a specific helper (yay, paru, etc.).
fn uninstall_aur_with_helper(helper: &str, packages: &[&str]) -> Result<()> {
    let (_default_helper, base_args) = PackageManager::Aur.uninstall_command();
    let mut args: Vec<&str> = base_args.to_vec();
    args.extend(packages);

    run_package_command(PackageManager::Aur, helper, &args)
        .with_context(|| format!("Failed to uninstall packages with {}", helper))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flathub_remote_is_recognized() {
        assert!(flathub_remote_listed("flathub"));
        assert!(flathub_remote_listed("fedora\n  flathub  \narch\n"));
        assert!(flathub_remote_listed("\tflathub\n"));
    }

    #[test]
    fn non_flathub_remotes_are_not_recognized() {
        assert!(!flathub_remote_listed(""));
        assert!(!flathub_remote_listed("\n\n"));
        assert!(!flathub_remote_listed("fedora\narch\n"));
        // Substrings and similar names must not count as flathub.
        assert!(!flathub_remote_listed("myflathub\nflathub-mirror\n"));
    }

    #[test]
    #[serial_test::serial]
    fn mise_install_uses_global_use_with_full_spec() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let bin_dir = temp.path().join("bin");
        std::fs::create_dir_all(&bin_dir)?;
        let log = temp.path().join("mise.log");
        let mise = bin_dir.join("mise");
        std::fs::write(
            &mise,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$MISE_TEST_LOG\"\n",
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&mise, std::fs::Permissions::from_mode(0o755))?;
        }
        let _path = crate::dot::test_util::EnvGuard::set("PATH", &bin_dir);
        let _home = crate::dot::test_util::EnvGuard::set("HOME", temp.path());
        let _log = crate::dot::test_util::EnvGuard::set("MISE_TEST_LOG", &log);

        let spec = "github:Open-Wine-Components/umu-launcher[asset_pattern=umu-launcher-*-zipapp.tar,bin_path=umu]@1.4.4";
        install_package_names(PackageManager::Mise, &[spec])?;

        let args = std::fs::read_to_string(log)?;
        assert_eq!(args.lines().collect::<Vec<_>>(), ["use", "-g", spec]);
        Ok(())
    }
}
