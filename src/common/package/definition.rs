//! Package definition - specifies how to install a package with a specific manager.

use super::PackageManager;
use crate::common::distro::OperatingSystem;

/// Manager-specific package specification.
///
/// Each variant carries only the data that makes sense for that package
/// manager. The shared distro filter lives on [`PackageDefinition`] so every
/// package source can be restricted to a set of distro families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Every supported manager has a spec variant, even if unused today.
pub enum PackageSpec {
    /// Arch Linux package name.
    Pacman(&'static str),
    /// Debian/Ubuntu package name.
    Apt(&'static str),
    /// Fedora/RHEL package name.
    Dnf(&'static str),
    /// openSUSE package name.
    Zypper(&'static str),
    /// Alpine package name.
    Apk(&'static str),
    /// Termux package name.
    Pkg(&'static str),
    /// Flatpak application ID.
    Flatpak(&'static str),
    /// Arch User Repository package name.
    Aur(&'static str),
    /// Cargo crate name.
    Cargo(&'static str),
    /// Snap package name.
    Snap(&'static str),
}

impl PackageSpec {
    /// Which package manager installs this specification.
    pub const fn manager(&self) -> PackageManager {
        match self {
            Self::Pacman(_) => PackageManager::Pacman,
            Self::Apt(_) => PackageManager::Apt,
            Self::Dnf(_) => PackageManager::Dnf,
            Self::Zypper(_) => PackageManager::Zypper,
            Self::Apk(_) => PackageManager::Apk,
            Self::Pkg(_) => PackageManager::Pkg,
            Self::Flatpak(_) => PackageManager::Flatpak,
            Self::Aur(_) => PackageManager::Aur,
            Self::Cargo(_) => PackageManager::Cargo,
            Self::Snap(_) => PackageManager::Snap,
        }
    }

    /// The package name, app ID, or crate name for display and lookup.
    pub const fn package_name(&self) -> &'static str {
        match self {
            Self::Pacman(name)
            | Self::Apt(name)
            | Self::Dnf(name)
            | Self::Zypper(name)
            | Self::Apk(name)
            | Self::Pkg(name)
            | Self::Flatpak(name)
            | Self::Aur(name)
            | Self::Cargo(name)
            | Self::Snap(name) => name,
        }
    }

    /// A shell command that installs this package.
    /// Returns a string like "pacman -S firefox" or "cargo install xcolor".
    pub fn install_hint(&self) -> String {
        match self.manager() {
            PackageManager::Pacman => format!("pacman -S {}", self.package_name()),
            PackageManager::Apt => format!("apt install {}", self.package_name()),
            PackageManager::Dnf => format!("dnf install {}", self.package_name()),
            PackageManager::Zypper => format!("zypper install {}", self.package_name()),
            PackageManager::Flatpak => format!("flatpak install flathub {}", self.package_name()),
            PackageManager::Aur => format!("yay -S {}", self.package_name()),
            PackageManager::Cargo => format!("cargo install {}", self.package_name()),
            PackageManager::Snap => format!("snap install {}", self.package_name()),
            PackageManager::Apk => format!("apk add {}", self.package_name()),
            PackageManager::Pkg => format!("pkg install {}", self.package_name()),
        }
    }
}

/// A specific package definition for a package manager.
///
/// This struct pairs a manager-specific [`PackageSpec`] with an optional
/// distro filter. `distros` is a general candidate filter: it applies to
/// every package source, including universal managers such as Flatpak or MISE,
/// not just native distro managers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackageDefinition {
    /// The manager-specific package specification.
    pub spec: PackageSpec,

    /// Optional: restrict this candidate to specific distro families.
    ///
    /// If `None`, applies to all distros.
    /// If `Some`, only applies if the current OS is in the list or is based on
    /// one in the list.
    pub distros: Option<&'static [OperatingSystem]>,
}

impl PackageDefinition {
    /// Create a new package definition with no distro restriction.
    pub const fn new(spec: PackageSpec) -> Self {
        Self {
            spec,
            distros: None,
        }
    }

    /// Restrict this package definition to the given distro families.
    #[allow(dead_code)]
    pub const fn with_distros(mut self, distros: &'static [OperatingSystem]) -> Self {
        self.distros = Some(distros);
        self
    }

    pub const fn pacman(package: &'static str) -> Self {
        Self::new(PackageSpec::Pacman(package))
    }

    pub const fn apt(package: &'static str) -> Self {
        Self::new(PackageSpec::Apt(package))
    }

    pub const fn dnf(package: &'static str) -> Self {
        Self::new(PackageSpec::Dnf(package))
    }

    pub const fn zypper(package: &'static str) -> Self {
        Self::new(PackageSpec::Zypper(package))
    }

    pub const fn apk(package: &'static str) -> Self {
        Self::new(PackageSpec::Apk(package))
    }

    #[allow(dead_code)]
    pub const fn pkg(package: &'static str) -> Self {
        Self::new(PackageSpec::Pkg(package))
    }

    pub const fn flatpak(app_id: &'static str) -> Self {
        Self::new(PackageSpec::Flatpak(app_id))
    }

    pub const fn aur(package: &'static str) -> Self {
        Self::new(PackageSpec::Aur(package))
    }

    pub const fn cargo(crate_name: &'static str) -> Self {
        Self::new(PackageSpec::Cargo(crate_name))
    }

    #[allow(dead_code)]
    pub const fn snap(name: &'static str) -> Self {
        Self::new(PackageSpec::Snap(name))
    }

    /// Which package manager this definition is for.
    pub const fn manager(&self) -> PackageManager {
        self.spec.manager()
    }

    /// The package name, app ID, or crate name for display and lookup.
    pub const fn package_name(&self) -> &'static str {
        self.spec.package_name()
    }

    /// Whether this definition applies to the given OS.
    /// Returns `true` if:
    /// - `distros` is `None` (no distro restriction), or
    /// - The OS is in the distros list, or
    /// - The OS is based on a distro in the list
    pub fn applies_to(&self, os: &OperatingSystem) -> bool {
        match self.distros {
            None => true, // Universal - applies to all distros with this manager
            Some(distros) => os.in_any_family(distros),
        }
    }

    /// Whether the package manager is available on this system.
    /// This checks if the package manager is available on the current system.
    pub fn is_available(&self) -> bool {
        self.manager().is_available()
    }

    /// A shell command that installs this package.
    pub fn install_hint(&self) -> String {
        self.spec.install_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new() {
        let pkg = PackageDefinition::pacman("firefox");
        assert_eq!(pkg.package_name(), "firefox");
        assert_eq!(pkg.manager(), PackageManager::Pacman);
        assert!(pkg.distros.is_none());
        assert_eq!(pkg.spec, PackageSpec::Pacman("firefox"));
    }

    #[test]
    fn test_applies_to_universal() {
        let pkg = PackageDefinition::pacman("firefox");
        // Universal packages apply to any distro
        assert!(pkg.applies_to(&OperatingSystem::Arch));
        assert!(pkg.applies_to(&OperatingSystem::Ubuntu));
    }

    #[test]
    fn distro_filter_applies_to_universal_sources() {
        let pkg = PackageDefinition::flatpak("io.mpv.Mpv")
            .with_distros(&[OperatingSystem::SteamOS, OperatingSystem::Bazzite]);

        assert!(pkg.applies_to(&OperatingSystem::SteamOS));
        assert!(pkg.applies_to(&OperatingSystem::Bazzite));
        assert!(!pkg.applies_to(&OperatingSystem::Arch));
        assert_eq!(pkg.manager(), PackageManager::Flatpak);
        assert_eq!(pkg.package_name(), "io.mpv.Mpv");
    }

    #[test]
    fn test_install_hint() {
        let pacman = PackageDefinition::pacman("firefox");
        assert_eq!(pacman.install_hint(), "pacman -S firefox");

        let flatpak = PackageDefinition::flatpak("org.mozilla.firefox");
        assert_eq!(
            flatpak.install_hint(),
            "flatpak install flathub org.mozilla.firefox"
        );
    }
}
