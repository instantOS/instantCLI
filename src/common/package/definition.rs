//! Package definition - specifies how to install a package with a specific manager.

use std::borrow::Cow;

use super::PackageManager;
use crate::common::distro::OperatingSystem;

/// Backend-specific specification for a MISE tool.
///
/// Backend options live inside the backend variant so options such as
/// `asset_pattern` cannot be attached to a backend that does not support them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Additional backends are part of the model even when not used yet.
pub enum MiseBackend {
    /// GitHub release backend, e.g. `github:owner/repo`.
    Github {
        repo: &'static str,
        asset_pattern: Option<&'static str>,
    },
    /// Direct HTTP download backend.
    Http { url: &'static str },
    /// Aqua registry backend.
    Aqua { package: &'static str },
}

impl MiseBackend {
    fn prefix(&self) -> String {
        match self {
            Self::Github { repo, .. } => format!("github:{repo}"),
            Self::Http { url } => format!("http:{url}"),
            Self::Aqua { package } => format!("aqua:{package}"),
        }
    }

    fn options(&self, bin_path: Option<&str>) -> Vec<String> {
        let mut options = Vec::new();
        if let Self::Github {
            asset_pattern: Some(pattern),
            ..
        } = self
        {
            options.push(format!("asset_pattern={pattern}"));
        }
        if let Some(bin_path) = bin_path {
            options.push(format!("bin_path={bin_path}"));
        }
        options
    }
}

/// A structured MISE tool specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiseTool {
    /// Human-readable tool name used for display and diagnostics.
    pub name: &'static str,
    /// Where MISE fetches the tool from.
    pub backend: MiseBackend,
    /// Pinned version requested from the backend.
    pub version: &'static str,
    /// Optional executable path within the installed tool.
    pub bin_path: Option<&'static str>,
}

impl MiseTool {
    /// Create a MISE tool specification without a custom binary path.
    pub const fn new(name: &'static str, backend: MiseBackend, version: &'static str) -> Self {
        Self {
            name,
            backend,
            version,
            bin_path: None,
        }
    }

    /// Set the executable path within the installed tool.
    pub const fn with_bin_path(mut self, bin_path: &'static str) -> Self {
        self.bin_path = Some(bin_path);
        self
    }

    /// Render the inline tool specification accepted by `mise use`.
    pub fn spec(&self) -> String {
        let mut spec = self.backend.prefix();
        let options = self.backend.options(self.bin_path);
        if !options.is_empty() {
            spec.push('[');
            spec.push_str(&options.join(","));
            spec.push(']');
        }
        if !self.version.is_empty() {
            spec.push('@');
            spec.push_str(self.version);
        }
        spec
    }

    /// A shell command that installs and activates this tool globally.
    pub fn install_hint(&self) -> String {
        format!(
            "mise use -g {}",
            crate::common::shell::shell_quote(&self.spec())
        )
    }
}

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
    /// Structured MISE tool specification.
    Mise(MiseTool),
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
            Self::Mise(_) => PackageManager::Mise,
        }
    }

    /// The package name, app ID, crate name, or tool name for display and lookup.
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
            Self::Mise(tool) => tool.name,
        }
    }

    /// The argument passed to the package manager during installation.
    ///
    /// Most managers take the package name directly; MISE takes the rendered
    /// tool specification including backend, options, and version.
    pub fn install_arg(&self) -> Cow<'static, str> {
        match self {
            Self::Mise(tool) => Cow::Owned(tool.spec()),
            _ => Cow::Borrowed(self.package_name()),
        }
    }

    /// A shell command that installs this package.
    /// Returns a string like "pacman -S firefox" or "cargo install xcolor".
    pub fn install_hint(&self) -> String {
        match self {
            Self::Pacman(name) => format!("pacman -S {name}"),
            Self::Apt(name) => format!("apt install {name}"),
            Self::Dnf(name) => format!("dnf install {name}"),
            Self::Zypper(name) => format!("zypper install {name}"),
            Self::Flatpak(app_id) => format!("flatpak install flathub {app_id}"),
            Self::Aur(name) => format!("yay -S {name}"),
            Self::Cargo(crate_name) => format!("cargo install {crate_name}"),
            Self::Snap(name) => format!("snap install {name}"),
            Self::Apk(name) => format!("apk add {name}"),
            Self::Pkg(name) => format!("pkg install {name}"),
            Self::Mise(tool) => tool.install_hint(),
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

    pub const fn mise(tool: MiseTool) -> Self {
        Self::new(PackageSpec::Mise(tool))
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

    /// The argument passed to the package manager during installation.
    pub fn install_arg(&self) -> Cow<'static, str> {
        self.spec.install_arg()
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

    #[test]
    fn mise_tool_renders_structured_specification() {
        let tool = MiseTool::new(
            "umu-launcher",
            MiseBackend::Github {
                repo: "Open-Wine-Components/umu-launcher",
                asset_pattern: Some("umu-launcher-*-zipapp.tar"),
            },
            "1.4.4",
        )
        .with_bin_path("umu");
        let pkg = PackageDefinition::mise(tool);

        assert_eq!(pkg.manager(), PackageManager::Mise);
        assert_eq!(pkg.package_name(), "umu-launcher");
        assert_eq!(
            pkg.install_arg(),
            "github:Open-Wine-Components/umu-launcher[asset_pattern=umu-launcher-*-zipapp.tar,bin_path=umu]@1.4.4"
        );
        assert_eq!(
            pkg.install_hint(),
            "mise use -g 'github:Open-Wine-Components/umu-launcher[asset_pattern=umu-launcher-*-zipapp.tar,bin_path=umu]@1.4.4'"
        );
    }

    #[test]
    fn mise_backends_only_render_their_own_options() {
        let github = MiseTool::new(
            "tool",
            MiseBackend::Github {
                repo: "owner/repo",
                asset_pattern: None,
            },
            "1.0.0",
        );
        assert_eq!(github.spec(), "github:owner/repo@1.0.0");

        let aqua = MiseTool::new(
            "tool",
            MiseBackend::Aqua {
                package: "owner/repo",
            },
            "2.0.0",
        );
        assert_eq!(aqua.spec(), "aqua:owner/repo@2.0.0");

        let http = MiseTool::new(
            "tool",
            MiseBackend::Http {
                url: "https://example.com/tool",
            },
            "3.0.0",
        )
        .with_bin_path("bin/tool");
        assert_eq!(
            http.spec(),
            "http:https://example.com/tool[bin_path=bin/tool]@3.0.0"
        );
    }
}
