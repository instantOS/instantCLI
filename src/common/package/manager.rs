//! Package manager enum and related functionality.

use std::path::PathBuf;

use crate::common::distro::OperatingSystem;

/// Represents how a package is installed - SINGLE SOURCE OF TRUTH for package managers.
///
/// Covers the host's native distro manager as well as the cross-platform ones
/// (Flatpak, Mise, AUR, Cargo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageManager {
    // =========================================================================
    // Native distro package managers (highest priority - tried first)
    // =========================================================================
    /// Pacman - Arch Linux family
    Pacman,
    /// APT - Debian/Ubuntu family
    Apt,
    /// DNF - Fedora/RHEL family
    Dnf,
    /// Zypper - OpenSUSE
    Zypper,
    /// APK - Alpine Linux family
    Apk,
    /// Pkg - Termux
    Pkg,

    // =========================================================================
    // Cross-platform / secondary package managers (tried as fallback)
    // Priority order: Flatpak/Snap (prebuilt) → Mise (prebuilt) → AUR (compiles) → Cargo (compiles)
    // =========================================================================
    /// Flatpak - prebuilt, sandboxed, low resource usage
    Flatpak,
    /// Mise - per-user tool manager for prebuilt CLI tools
    Mise,
    /// AUR (Arch User Repository) - compiles from source
    Aur,
    /// Cargo - Rust packages, compiles from source, most resource intensive
    Cargo,
    /// Snap - Canonical's package format (future)
    Snap,
}

impl PackageManager {
    /// Returns true if this is a system/native package manager.
    ///
    /// Native package managers are the primary package management system for a distribution.
    pub fn is_native(&self) -> bool {
        matches!(
            self,
            Self::Pacman | Self::Apt | Self::Dnf | Self::Zypper | Self::Apk | Self::Pkg
        )
    }

    /// Returns true if this is a cross-platform/fallback package manager.
    ///
    /// Universal package managers work across multiple distributions.
    pub fn is_universal(&self) -> bool {
        !self.is_native()
    }

    /// AUR helpers still install through pacman and require a writable system.
    pub fn supports_immutable_system(self) -> bool {
        matches!(self, Self::Flatpak | Self::Mise | Self::Cargo | Self::Snap)
    }

    /// Returns the priority for installation (lower = preferred).
    ///
    /// Priority is based on resource usage: prebuilt packages preferred over compiled ones.
    /// - 0: Native package managers (highest priority)
    /// - 1: Flatpak/Snap (prebuilt)
    /// - 2: Mise (prebuilt CLI tools)
    /// - 3: AUR (compiles)
    /// - 4: Cargo (compiles, most resource intensive)
    pub fn priority(&self) -> u8 {
        match self {
            // Native package managers - highest priority (prebuilt packages)
            Self::Pacman | Self::Apt | Self::Dnf | Self::Zypper | Self::Apk | Self::Pkg => 0,
            // Flatpak/Snap - prebuilt, sandboxed, low resource usage
            Self::Flatpak | Self::Snap => 1,
            // Mise - prebuilt CLI tools, installed per user
            Self::Mise => 2,
            // AUR - compiles from source, moderate resource usage
            Self::Aur => 3,
            // Cargo - compiles from source, highest resource usage
            Self::Cargo => 4,
        }
    }

    /// Whether this manager is available on the current system.
    /// For native managers, this delegates to `OperatingSystem::native_package_manager()`
    /// to avoid duplicating the OS → manager mapping logic.
    pub fn is_available(&self) -> bool {
        match self {
            // Native managers - delegate to OperatingSystem
            Self::Pacman | Self::Apt | Self::Dnf | Self::Zypper | Self::Apk | Self::Pkg => {
                OperatingSystem::detect().native_package_manager() == Some(*self)
            }

            // Cross-platform managers - check binary availability
            Self::Flatpak => which::which("flatpak").is_ok(),
            Self::Mise => mise_binary().is_some(),
            Self::Aur => {
                OperatingSystem::detect().in_family(&OperatingSystem::Arch)
                    && detect_aur_helper().is_some()
            }
            Self::Cargo => which::which("cargo").is_ok(),
            Self::Snap => which::which("snap").is_ok(),
        }
    }

    /// The command and base arguments used to install packages.
    /// Returns the command and base arguments used to install packages.
    pub fn install_command(&self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Pacman => ("sudo", &["pacman", "-S", "--noconfirm"]),
            Self::Apt => ("sudo", &["apt", "install", "-y"]),
            Self::Dnf => ("sudo", &["dnf", "install", "-y"]),
            Self::Zypper => ("sudo", &["zypper", "install", "-y"]),
            Self::Apk if nix::unistd::geteuid().is_root() => {
                ("apk", &["--wait", "60", "--no-cache", "add"])
            }
            Self::Apk if which::which("sudo").is_ok() => {
                ("sudo", &["apk", "--wait", "60", "--no-cache", "add"])
            }
            Self::Apk => ("doas", &["apk", "--wait", "60", "--no-cache", "add"]),
            Self::Pkg => ("pkg", &["install", "-y"]),
            Self::Flatpak => ("flatpak", &["install", "-y", "flathub"]),
            Self::Mise => ("mise", &["use", "-g"]),
            Self::Aur => {
                // Will be handled specially to use detected AUR helper
                ("yay", &["-S", "--noconfirm"])
            }
            Self::Cargo => ("cargo", &["install"]),
            Self::Snap => ("sudo", &["snap", "install"]),
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Pacman => "Pacman",
            Self::Apt => "APT",
            Self::Dnf => "DNF",
            Self::Zypper => "Zypper",
            Self::Apk => "APK",
            Self::Pkg => "Pkg",
            Self::Flatpak => "Flatpak",
            Self::Mise => "Mise",
            Self::Aur => "AUR",
            Self::Cargo => "Cargo",
            Self::Snap => "Snap",
        }
    }

    /// Get the lowercase identifier for this package manager.
    ///
    /// This is used for fzf source prefixes and serialization.
    /// Examples: "pacman", "apt", "snap", "aur"
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pacman => "pacman",
            Self::Apt => "apt",
            Self::Dnf => "dnf",
            Self::Zypper => "zypper",
            Self::Apk => "apk",
            Self::Pkg => "pkg",
            Self::Flatpak => "flatpak",
            Self::Mise => "mise",
            Self::Aur => "aur",
            Self::Cargo => "cargo",
            Self::Snap => "snap",
        }
    }

    /// The command and base arguments used to uninstall packages.
    /// Returns the command and base arguments used to uninstall packages.
    pub fn uninstall_command(&self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Pacman => ("sudo", &["pacman", "-R", "--noconfirm"]),
            Self::Apt => ("sudo", &["apt", "remove", "-y"]),
            Self::Dnf => ("sudo", &["dnf", "remove", "-y"]),
            Self::Zypper => ("sudo", &["zypper", "remove", "-y"]),
            Self::Apk if nix::unistd::geteuid().is_root() => ("apk", &["--wait", "60", "del"]),
            Self::Apk if which::which("sudo").is_ok() => ("sudo", &["apk", "--wait", "60", "del"]),
            Self::Apk => ("doas", &["apk", "--wait", "60", "del"]),
            Self::Pkg => ("pkg", &["uninstall", "-y"]),
            Self::Flatpak => ("flatpak", &["uninstall", "-y"]),
            Self::Mise => ("mise", &["unuse", "-g"]),
            Self::Aur => ("yay", &["-R", "--noconfirm"]),
            Self::Cargo => ("cargo", &["uninstall"]),
            Self::Snap => ("sudo", &["snap", "remove"]),
        }
    }
}

impl std::fmt::Display for PackageManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

impl std::str::FromStr for PackageManager {
    type Err = String;

    /// Parse a package manager from its string identifier.
    /// This is used to map fzf source prefixes to package managers.
    /// Supports both lowercase identifiers and legacy "arch" for Pacman.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pacman" | "arch" | "repo" => Ok(PackageManager::Pacman),
            "apt" => Ok(PackageManager::Apt),
            "dnf" => Ok(PackageManager::Dnf),
            "zypper" => Ok(PackageManager::Zypper),
            "apk" => Ok(PackageManager::Apk),
            "pkg" => Ok(PackageManager::Pkg),
            "flatpak" => Ok(PackageManager::Flatpak),
            "mise" => Ok(PackageManager::Mise),
            "aur" => Ok(PackageManager::Aur),
            "cargo" => Ok(PackageManager::Cargo),
            "snap" => Ok(PackageManager::Snap),
            _ => Err(format!("Unknown package manager: {}", s)),
        }
    }
}

/// Locate the mise executable.
///
/// Steam launches INS with a minimal `PATH` that often omits `~/.local/bin`,
/// so fall back to the standard per-user install location when `mise` is not
/// on `PATH`.
pub(crate) fn mise_binary() -> Option<PathBuf> {
    if let Ok(path) = which::which("mise") {
        return Some(path);
    }
    let candidate = dirs::home_dir()?.join(".local/bin/mise");
    candidate.is_file().then_some(candidate)
}

/// The first available AUR helper on this system.
/// Returns the name of the first available AUR helper found.
pub fn detect_aur_helper() -> Option<&'static str> {
    const AUR_HELPERS: &[&str] = &["yay", "paru", "pikaur", "trizen"];

    AUR_HELPERS
        .iter()
        .find(|&helper| which::which(helper).is_ok())
        .map(|v| v as _)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apk_is_native_and_has_add_del_commands() {
        let manager = PackageManager::Apk;
        assert!(manager.is_native());
        assert!(!manager.is_universal());
        assert_eq!(manager.priority(), 0);
        assert_eq!(manager.as_str().parse::<PackageManager>(), Ok(manager));
        let (program, args) = manager.install_command();
        assert!(matches!(program, "apk" | "sudo" | "doas"));
        assert_eq!(args.last(), Some(&"add"));
        assert!(args.windows(2).any(|pair| pair == ["--wait", "60"]));
        let (_, args) = manager.uninstall_command();
        assert_eq!(args.last(), Some(&"del"));
        assert!(args.windows(2).any(|pair| pair == ["--wait", "60"]));
    }

    #[test]
    fn test_is_native() {
        assert!(PackageManager::Pacman.is_native());
        assert!(PackageManager::Apt.is_native());
        assert!(PackageManager::Dnf.is_native());
        assert!(PackageManager::Zypper.is_native());

        assert!(!PackageManager::Flatpak.is_native());
        assert!(!PackageManager::Mise.is_native());
        assert!(!PackageManager::Aur.is_native());
        assert!(!PackageManager::Cargo.is_native());
        assert!(!PackageManager::Snap.is_native());
    }

    #[test]
    fn immutable_backends_exclude_system_installers() {
        assert!(!PackageManager::Aur.supports_immutable_system());
        assert!(!PackageManager::Pacman.supports_immutable_system());
        assert!(PackageManager::Flatpak.supports_immutable_system());
        assert!(PackageManager::Mise.supports_immutable_system());
    }

    #[test]
    fn test_is_universal() {
        assert!(!PackageManager::Pacman.is_universal());
        assert!(PackageManager::Flatpak.is_universal());
        assert!(PackageManager::Mise.is_universal());
        assert!(PackageManager::Cargo.is_universal());
        assert!(PackageManager::Snap.is_universal());
    }

    #[test]
    fn test_priority() {
        // Native managers have highest priority (0)
        assert_eq!(PackageManager::Pacman.priority(), 0);
        assert_eq!(PackageManager::Apt.priority(), 0);

        // Flatpak/Snap next (1)
        assert_eq!(PackageManager::Flatpak.priority(), 1);
        assert_eq!(PackageManager::Snap.priority(), 1);

        // Mise (2)
        assert_eq!(PackageManager::Mise.priority(), 2);

        // AUR (3)
        assert_eq!(PackageManager::Aur.priority(), 3);

        // Cargo last (4)
        assert_eq!(PackageManager::Cargo.priority(), 4);
    }

    #[test]
    fn test_display_name() {
        assert_eq!(PackageManager::Pacman.display_name(), "Pacman");
        assert_eq!(PackageManager::Apt.display_name(), "APT");
        assert_eq!(PackageManager::Flatpak.display_name(), "Flatpak");
        assert_eq!(PackageManager::Mise.display_name(), "Mise");
        assert_eq!(PackageManager::Snap.display_name(), "Snap");
    }

    #[test]
    fn test_snap_commands() {
        let (cmd, args) = PackageManager::Snap.install_command();
        assert_eq!(cmd, "sudo");
        assert_eq!(args, &["snap", "install"]);

        let (cmd, args) = PackageManager::Snap.uninstall_command();
        assert_eq!(cmd, "sudo");
        assert_eq!(args, &["snap", "remove"]);
    }

    #[test]
    fn test_mise_commands() {
        let (cmd, args) = PackageManager::Mise.install_command();
        assert_eq!(cmd, "mise");
        assert_eq!(args, &["use", "-g"]);

        let (cmd, args) = PackageManager::Mise.uninstall_command();
        assert_eq!(cmd, "mise");
        assert_eq!(args, &["unuse", "-g"]);
    }

    #[test]
    fn test_from_str() {
        use std::str::FromStr;

        // Standard identifiers
        assert_eq!(
            PackageManager::from_str("pacman").unwrap(),
            PackageManager::Pacman
        );
        assert_eq!(
            PackageManager::from_str("apt").unwrap(),
            PackageManager::Apt
        );
        assert_eq!(
            PackageManager::from_str("dnf").unwrap(),
            PackageManager::Dnf
        );
        assert_eq!(
            PackageManager::from_str("zypper").unwrap(),
            PackageManager::Zypper
        );
        assert_eq!(
            PackageManager::from_str("pkg").unwrap(),
            PackageManager::Pkg
        );
        assert_eq!(
            PackageManager::from_str("flatpak").unwrap(),
            PackageManager::Flatpak
        );
        assert_eq!(
            PackageManager::from_str("mise").unwrap(),
            PackageManager::Mise
        );
        assert_eq!(
            PackageManager::from_str("aur").unwrap(),
            PackageManager::Aur
        );
        assert_eq!(
            PackageManager::from_str("cargo").unwrap(),
            PackageManager::Cargo
        );
        assert_eq!(
            PackageManager::from_str("snap").unwrap(),
            PackageManager::Snap
        );

        // Legacy/arch identifiers
        assert_eq!(
            PackageManager::from_str("arch").unwrap(),
            PackageManager::Pacman
        );
        assert_eq!(
            PackageManager::from_str("repo").unwrap(),
            PackageManager::Pacman
        );

        // Unknown identifier
        assert!(PackageManager::from_str("unknown").is_err());
    }

    #[test]
    fn test_as_str_roundtrip() {
        use std::str::FromStr;

        // Verify all managers can roundtrip through as_str() and from_str()
        let managers = [
            PackageManager::Pacman,
            PackageManager::Apt,
            PackageManager::Dnf,
            PackageManager::Zypper,
            PackageManager::Apk,
            PackageManager::Pkg,
            PackageManager::Flatpak,
            PackageManager::Mise,
            PackageManager::Aur,
            PackageManager::Cargo,
            PackageManager::Snap,
        ];

        for manager in managers {
            let s = manager.as_str();
            let parsed = PackageManager::from_str(s).unwrap();
            assert_eq!(manager, parsed, "Roundtrip failed for {:?}", manager);
        }
    }

    #[test]
    fn test_as_str_values() {
        assert_eq!(PackageManager::Pacman.as_str(), "pacman");
        assert_eq!(PackageManager::Apt.as_str(), "apt");
        assert_eq!(PackageManager::Dnf.as_str(), "dnf");
        assert_eq!(PackageManager::Zypper.as_str(), "zypper");
        assert_eq!(PackageManager::Pkg.as_str(), "pkg");
        assert_eq!(PackageManager::Flatpak.as_str(), "flatpak");
        assert_eq!(PackageManager::Mise.as_str(), "mise");
        assert_eq!(PackageManager::Aur.as_str(), "aur");
        assert_eq!(PackageManager::Cargo.as_str(), "cargo");
        assert_eq!(PackageManager::Snap.as_str(), "snap");
    }
}
