//! Common package dependencies used across the CLI
//!
//! This module provides Dependency definitions for packages used across
//! multiple modules (arch installer, game saves, doctor checks, etc.)

use crate::common::package::{Dependency, PackageDefinition, PackageManager};
use crate::common::requirements::DependencyProbe;

// =============================================================================
// Core CLI Dependencies
// =============================================================================

pub static FZF: Dependency = Dependency {
    name: "fzf",
    packages: &[
        PackageDefinition::new("fzf", PackageManager::Pacman),
        PackageDefinition::new("fzf", PackageManager::Apk),
        PackageDefinition::new("fzf", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("fzf")],
};

pub static GIT: Dependency = Dependency {
    name: "git",
    packages: &[
        PackageDefinition::new("git", PackageManager::Pacman),
        PackageDefinition::new("git", PackageManager::Apk),
        PackageDefinition::new("git", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("git")],
};

pub static DELTA: Dependency = Dependency {
    name: "delta",
    packages: &[
        PackageDefinition::new("git-delta", PackageManager::Pacman),
        PackageDefinition::new("delta", PackageManager::Apk),
        PackageDefinition::new("git-delta", PackageManager::Apt),
        PackageDefinition::new("git-delta", PackageManager::Dnf),
        PackageDefinition::new("git-delta", PackageManager::Cargo),
    ],
    probes: &[DependencyProbe::WhichSucceeds("delta")],
};

pub static GUM: Dependency = Dependency {
    name: "gum",
    packages: &[
        PackageDefinition::new("gum", PackageManager::Pacman),
        PackageDefinition::new("gum", PackageManager::Apk),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gum")],
};

pub static CFDISK: Dependency = Dependency {
    name: "cfdisk",
    packages: &[
        PackageDefinition::new("cfdisk", PackageManager::Apk),
        PackageDefinition::new("util-linux", PackageManager::Pacman),
        PackageDefinition::new("fdisk", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("cfdisk")],
};

/// btrfs formatting and subvolume tools used by the Arch installer.
pub static BTRFS_PROGS: Dependency = Dependency {
    name: "btrfs-progs",
    packages: &[
        PackageDefinition::new("btrfs-progs", PackageManager::Apk),
        PackageDefinition::new("btrfs-progs", PackageManager::Pacman),
        PackageDefinition::new("btrfs-progs", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("mkfs.btrfs")],
};

/// NTFS userspace utilities (mkntfs, ntfsresize, ...).
///
/// Required for dual-boot NTFS partition resize detection and execution.
/// On Arch these split out of `ntfs-3g` into the `ntfsprogs` package; Debian
/// and Ubuntu ship the same name.
pub static NTFSPROGS: Dependency = Dependency {
    name: "ntfsprogs",
    packages: &[
        PackageDefinition::new("ntfs-3g-progs", PackageManager::Apk),
        PackageDefinition::new("ntfsprogs", PackageManager::Pacman),
        PackageDefinition::new("ntfsprogs", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("ntfsresize")],
};

/// NTFS FUSE driver, for mounting existing Windows NTFS partitions during
/// dual-boot installation.
pub static NTFS_3G: Dependency = Dependency {
    name: "ntfs-3g",
    packages: &[
        PackageDefinition::new("ntfs-3g", PackageManager::Apk),
        PackageDefinition::new("ntfs-3g", PackageManager::Pacman),
        PackageDefinition::new("ntfs-3g", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("ntfs-3g")],
};

/// The Arch installation toolchain: `pacstrap`, `arch-chroot` and `genfstab`.
///
/// Every non-`ins` tool the execution layer shells out to comes from this one
/// package, so one test decides whether it is usable — `is_installed` passes
/// when *any* test succeeds, and the three binaries are never split across
/// packages. Installing instantOS from a running system needs it present,
/// which is what makes this a preflight dependency rather than an assumed
/// one.
pub static ARCH_INSTALL_SCRIPTS: Dependency = Dependency {
    name: "arch-install-scripts",
    packages: &[
        PackageDefinition::new("arch-install-scripts", PackageManager::Apk),
        PackageDefinition::new("arch-install-scripts", PackageManager::Pacman),
        PackageDefinition::new("arch-install-scripts", PackageManager::Apt),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("pacstrap"),
        DependencyProbe::WhichSucceeds("arch-chroot"),
        DependencyProbe::WhichSucceeds("genfstab"),
    ],
};

/// The Artix installation toolchain: `basestrap`, `artix-chroot` and
/// `fstabgen`.
///
/// Artix ships these as `artools-base` instead of `arch-install-scripts`. The
/// three binaries are the direct counterparts of `pacstrap`, `arch-chroot` and
/// `genfstab`, so the same single-package reasoning as
/// [`ARCH_INSTALL_SCRIPTS`] applies.
pub static ARTOOLS_BASE: Dependency = Dependency {
    name: "artools-base",
    packages: &[PackageDefinition::new(
        "artools-base",
        PackageManager::Pacman,
    )],
    probes: &[
        DependencyProbe::WhichSucceeds("basestrap"),
        DependencyProbe::WhichSucceeds("artix-chroot"),
        DependencyProbe::WhichSucceeds("fstabgen"),
    ],
};

// =============================================================================
// System Upgrade
// =============================================================================

pub static TOPGRADE: Dependency = Dependency {
    name: "topgrade",
    packages: &[
        PackageDefinition::new("topgrade", PackageManager::Pacman),
        PackageDefinition::new("topgrade", PackageManager::Apk),
    ],
    probes: &[DependencyProbe::WhichSucceeds("topgrade")],
};

// =============================================================================
// Game Save Management
// =============================================================================

pub static RESTIC: Dependency = Dependency {
    name: "restic",
    packages: &[
        PackageDefinition::new("restic", PackageManager::Pacman),
        PackageDefinition::new("restic", PackageManager::Apk),
        PackageDefinition::new("restic", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("restic")],
};

pub static UMU_LAUNCHER: Dependency = Dependency {
    name: "umu-launcher",
    packages: &[
        PackageDefinition::new("umu-launcher", PackageManager::Pacman),
        PackageDefinition::new("umu-launcher", PackageManager::Dnf),
        PackageDefinition::new("umu-launcher", PackageManager::Aur),
    ],
    probes: &[DependencyProbe::WhichSucceeds("umu-run")],
};

// =============================================================================
// Doctor Checks
// =============================================================================

pub static PACMAN_CONTRIB: Dependency = Dependency {
    name: "pacman-contrib",
    packages: &[PackageDefinition::new(
        "pacman-contrib",
        PackageManager::Pacman,
    )],
    probes: &[
        DependencyProbe::WhichSucceeds("paccache"),
        DependencyProbe::WhichSucceeds("checkupdates"),
    ],
};

pub static SMARTMONTOOLS: Dependency = Dependency {
    name: "smartmontools",
    packages: &[
        PackageDefinition::new("smartmontools", PackageManager::Pacman),
        PackageDefinition::new("smartmontools", PackageManager::Apk),
        PackageDefinition::new("smartmontools", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("smartctl")],
};

#[cfg(test)]
mod tests {
    use super::*;

    fn tested_commands(dependency: &Dependency) -> Vec<&'static str> {
        dependency
            .probes
            .iter()
            .filter_map(|test| match test {
                DependencyProbe::WhichSucceeds(command) => Some(*command),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn artix_tools_cover_basestrap_chroot_and_fstab() {
        assert_eq!(ARTOOLS_BASE.name, "artools-base");
        assert_eq!(ARTOOLS_BASE.packages.len(), 1);
        assert_eq!(ARTOOLS_BASE.packages[0].package_name, "artools-base");
        assert_eq!(ARTOOLS_BASE.packages[0].manager, PackageManager::Pacman);
        assert_eq!(
            tested_commands(&ARTOOLS_BASE),
            ["basestrap", "artix-chroot", "fstabgen"]
        );
    }

    #[test]
    fn arch_install_scripts_still_use_the_arch_toolchain() {
        assert_eq!(ARCH_INSTALL_SCRIPTS.name, "arch-install-scripts");
        assert_eq!(
            tested_commands(&ARCH_INSTALL_SCRIPTS),
            ["pacstrap", "arch-chroot", "genfstab"]
        );
    }
}
