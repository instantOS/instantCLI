//! Common package dependencies used across the CLI
//!
//! This module provides Dependency definitions for packages used across
//! multiple modules (arch installer, game saves, doctor checks, etc.)

use crate::common::package::{Dependency, MiseBackend, MiseTool, PackageDefinition};
use crate::common::requirements::DependencyProbe;

// =============================================================================
// Core CLI Dependencies
// =============================================================================

pub static FZF: Dependency = Dependency {
    name: "fzf",
    packages: &[
        PackageDefinition::pacman("fzf"),
        PackageDefinition::apk("fzf"),
        PackageDefinition::apt("fzf"),
        PackageDefinition::mise(MiseTool::new(
            "fzf",
            MiseBackend::Aqua {
                package: "junegunn/fzf",
            },
            "0.76.0",
        )),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("fzf"),
        DependencyProbe::MiseTool { binary: "fzf" },
    ],
};

pub static GIT: Dependency = Dependency {
    name: "git",
    packages: &[
        PackageDefinition::pacman("git"),
        PackageDefinition::apk("git"),
        PackageDefinition::apt("git"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("git")],
};

pub static LAZYGIT: Dependency = Dependency {
    name: "lazygit",
    packages: &[
        PackageDefinition::pacman("lazygit"),
        PackageDefinition::apk("lazygit"),
        PackageDefinition::mise(MiseTool::new(
            "lazygit",
            MiseBackend::Aqua {
                package: "jesseduffield/lazygit",
            },
            "0.69.0",
        )),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("lazygit"),
        DependencyProbe::MiseTool { binary: "lazygit" },
    ],
};

pub static DELTA: Dependency = Dependency {
    name: "delta",
    packages: &[
        PackageDefinition::pacman("git-delta"),
        PackageDefinition::apk("delta"),
        PackageDefinition::apt("git-delta"),
        PackageDefinition::dnf("git-delta"),
        PackageDefinition::cargo("git-delta"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("delta")],
};

pub static GUM: Dependency = Dependency {
    name: "gum",
    packages: &[
        PackageDefinition::pacman("gum"),
        PackageDefinition::apk("gum"),
        PackageDefinition::mise(MiseTool::new(
            "gum",
            MiseBackend::Aqua {
                package: "charmbracelet/gum",
            },
            "0.17.0",
        )),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("gum"),
        DependencyProbe::MiseTool { binary: "gum" },
    ],
};

pub static CFDISK: Dependency = Dependency {
    name: "cfdisk",
    packages: &[
        PackageDefinition::apk("cfdisk"),
        PackageDefinition::pacman("util-linux"),
        PackageDefinition::apt("fdisk"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("cfdisk")],
};

/// btrfs formatting and subvolume tools used by the Arch installer.
pub static BTRFS_PROGS: Dependency = Dependency {
    name: "btrfs-progs",
    packages: &[
        PackageDefinition::apk("btrfs-progs"),
        PackageDefinition::pacman("btrfs-progs"),
        PackageDefinition::apt("btrfs-progs"),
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
        PackageDefinition::apk("ntfs-3g-progs"),
        PackageDefinition::pacman("ntfsprogs"),
        PackageDefinition::apt("ntfsprogs"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("ntfsresize")],
};

/// NTFS FUSE driver, for mounting existing Windows NTFS partitions during
/// dual-boot installation.
pub static NTFS_3G: Dependency = Dependency {
    name: "ntfs-3g",
    packages: &[
        PackageDefinition::apk("ntfs-3g"),
        PackageDefinition::pacman("ntfs-3g"),
        PackageDefinition::apt("ntfs-3g"),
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
        PackageDefinition::apk("arch-install-scripts"),
        PackageDefinition::pacman("arch-install-scripts"),
        PackageDefinition::apt("arch-install-scripts"),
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
    packages: &[PackageDefinition::pacman("artools-base")],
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
        PackageDefinition::pacman("topgrade"),
        PackageDefinition::apk("topgrade"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("topgrade")],
};

// =============================================================================
// Game Menu
// =============================================================================

/// Terminal emulator used by the game menu for Kitty Graphics Protocol previews.
///
/// On immutable systems such as SteamOS the native package is skipped and MISE
/// installs the official Kitty release archive into the user's home directory.
/// The archive ships both `kitty` and `kitten` in its `bin/` directory.
pub static KITTY: Dependency = Dependency {
    name: "kitty",
    packages: &[
        PackageDefinition::pacman("kitty"),
        PackageDefinition::apt("kitty"),
        PackageDefinition::mise(MiseTool::new(
            "kitty",
            MiseBackend::Github {
                repo: "kovidgoyal/kitty",
                asset_pattern: Some("kitty-*-x86_64.txz"),
            },
            "0.51.1",
        )),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("kitty"),
        DependencyProbe::MiseTool { binary: "kitty" },
    ],
};

// =============================================================================
// Game Save Management
// =============================================================================

pub static RESTIC: Dependency = Dependency {
    name: "restic",
    packages: &[
        PackageDefinition::pacman("restic"),
        PackageDefinition::apk("restic"),
        PackageDefinition::apt("restic"),
        PackageDefinition::mise(MiseTool::new(
            "restic",
            MiseBackend::Aqua {
                package: "restic/restic",
            },
            "0.20.0",
        )),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("restic"),
        DependencyProbe::MiseTool { binary: "restic" },
    ],
};

pub static RCLONE: Dependency = Dependency {
    name: "rclone",
    packages: &[
        PackageDefinition::apk("rclone"),
        PackageDefinition::pacman("rclone"),
        PackageDefinition::apt("rclone"),
        PackageDefinition::dnf("rclone"),
        PackageDefinition::zypper("rclone"),
        PackageDefinition::mise(MiseTool::new(
            "rclone",
            MiseBackend::Aqua {
                package: "rclone/rclone",
            },
            "1.76.0",
        )),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("rclone"),
        DependencyProbe::MiseTool { binary: "rclone" },
    ],
};

pub static UMU_LAUNCHER: Dependency = Dependency {
    name: "umu-launcher",
    packages: &[
        PackageDefinition::pacman("umu-launcher"),
        PackageDefinition::dnf("umu-launcher"),
        PackageDefinition::mise(
            MiseTool::new(
                "umu-launcher",
                MiseBackend::Github {
                    repo: "Open-Wine-Components/umu-launcher",
                    asset_pattern: Some("umu-launcher-*-zipapp.tar"),
                },
                "1.4.4",
            )
            .with_bin_path("umu"),
        ),
        PackageDefinition::aur("umu-launcher"),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("umu-run"),
        DependencyProbe::MiseTool { binary: "umu-run" },
    ],
};

// =============================================================================
// Doctor Checks
// =============================================================================

pub static PACMAN_CONTRIB: Dependency = Dependency {
    name: "pacman-contrib",
    packages: &[PackageDefinition::pacman("pacman-contrib")],
    probes: &[
        DependencyProbe::WhichSucceeds("paccache"),
        DependencyProbe::WhichSucceeds("checkupdates"),
    ],
};

pub static SMARTMONTOOLS: Dependency = Dependency {
    name: "smartmontools",
    packages: &[
        PackageDefinition::pacman("smartmontools"),
        PackageDefinition::apk("smartmontools"),
        PackageDefinition::apt("smartmontools"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("smartctl")],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::package::PackageManager;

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
        assert_eq!(ARTOOLS_BASE.packages[0].package_name(), "artools-base");
        assert_eq!(ARTOOLS_BASE.packages[0].manager(), PackageManager::Pacman);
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

    #[test]
    fn appimage_tools_have_pinned_mise_fallbacks() {
        for (dependency, binary) in [
            (&FZF, "fzf"),
            (&GUM, "gum"),
            (&LAZYGIT, "lazygit"),
            (&RESTIC, "restic"),
            (&RCLONE, "rclone"),
        ] {
            let mise = dependency
                .packages
                .iter()
                .find(|package| package.manager() == PackageManager::Mise)
                .unwrap_or_else(|| panic!("{} should have a Mise package", dependency.name));
            assert_eq!(mise.package_name(), binary);
            assert!(mise.install_arg().starts_with("aqua:"));
            assert!(matches!(
                dependency.probes.last(),
                Some(DependencyProbe::MiseTool { binary: probe_binary }) if *probe_binary == binary
            ));
        }
    }

    #[test]
    fn kitty_includes_pinned_mise_github_release_and_probes() {
        let mise = KITTY
            .packages
            .iter()
            .find(|package| package.manager() == PackageManager::Mise)
            .expect("Kitty should have a Mise package");
        assert_eq!(mise.package_name(), "kitty");
        assert_eq!(
            mise.install_arg(),
            "github:kovidgoyal/kitty[asset_pattern=kitty-*-x86_64.txz]@0.51.1"
        );
        assert!(matches!(
            KITTY.probes[0],
            DependencyProbe::WhichSucceeds("kitty")
        ));
        assert!(matches!(
            KITTY.probes[1],
            DependencyProbe::MiseTool { binary: "kitty" }
        ));
    }

    #[test]
    fn umu_launcher_includes_pinned_mise_package_and_probe() {
        let mise = UMU_LAUNCHER
            .packages
            .iter()
            .find(|package| package.manager() == PackageManager::Mise)
            .expect("UMU should have a Mise package");
        assert_eq!(mise.package_name(), "umu-launcher");
        assert_eq!(
            mise.install_arg(),
            "github:Open-Wine-Components/umu-launcher[asset_pattern=umu-launcher-*-zipapp.tar,bin_path=umu]@1.4.4"
        );
        assert!(matches!(
            UMU_LAUNCHER.probes[0],
            DependencyProbe::WhichSucceeds("umu-run")
        ));
        assert!(matches!(
            UMU_LAUNCHER.probes[1],
            DependencyProbe::MiseTool { binary: "umu-run" }
        ));
    }
}
