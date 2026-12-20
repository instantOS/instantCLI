//! Dependency - a requirement that can be satisfied by one of multiple packages.

use super::PackageDefinition;
use crate::common::distro::OperatingSystem;
use crate::common::requirements::DependencyProbe;

/// A unified dependency that can be satisfied by one of multiple packages.
///
/// A dependency represents something that needs to be installed (e.g., "Firefox browser").
/// It can be satisfied by any of its defined packages - the system will automatically
/// select the best one based on the current OS and package manager availability.
///
/// # Priority Selection
///
/// When selecting which package to install:
/// 1. Native package managers are tried first (Pacman, Apt, Dnf, Zypper, Apk, Pkg)
/// 2. Then cross-platform managers in priority order (Flatpak → AUR → Cargo)
/// 3. Within the native manager, distro-specific packages take precedence
///
/// # Example
///
/// ```ignore
/// use crate::common::package::{Dependency, PackageDefinition, PackageManager};
/// use crate::common::requirements::DependencyProbe;
///
/// static FIREFOX: Dependency = Dependency {
///     name: "Firefox",
///     packages: &[
///         PackageDefinition::new("firefox", PackageManager::Pacman),
///         PackageDefinition::new("firefox", PackageManager::Apt),
///         PackageDefinition::new("org.mozilla.firefox", PackageManager::Flatpak),
///     ],
///     probes: &[DependencyProbe::WhichSucceeds("firefox")],
/// };
/// ```
#[derive(Debug, Clone)]
pub struct Dependency {
    /// Human-readable name for the dependency.
    pub name: &'static str,

    /// Available packages that can satisfy this dependency.
    ///
    /// The order matters for packages with the same manager - earlier packages
    /// in the list are preferred.
    pub packages: &'static [PackageDefinition],

    /// Tests to verify the dependency is satisfied.
    ///
    /// At least one test must pass for the dependency to be considered installed.
    pub probes: &'static [DependencyProbe],
}

impl Dependency {
    /// Whether this dependency is already installed.
    /// Returns `true` if any of the install tests pass.
    pub fn is_installed(&self) -> bool {
        self.probes.iter().any(|test| test.run())
    }

    /// The best package to install on the current system.
    /// Returns `None` if no suitable package is found.
    ///
    /// Selection algorithm:
    /// 1. Try to find a package for the native package manager
    /// 2. If not found, try universal package managers in priority order
    pub fn get_best_package(&self) -> Option<&PackageDefinition> {
        self.get_best_package_for(&OperatingSystem::detect())
    }

    fn get_best_package_for(&self, current_os: &OperatingSystem) -> Option<&PackageDefinition> {
        // Native package managers cannot modify immutable systems reliably.
        if !current_os.is_immutable()
            && let Some(manager) = current_os.native_package_manager()
        {
            for pkg in self.packages {
                if pkg.manager == manager && pkg.applies_to(current_os) {
                    return Some(pkg);
                }
            }
        }

        // Universal package managers in priority order.
        let mut universal_packages: Vec<_> = self
            .packages
            .iter()
            .filter(|p| p.manager.is_universal() && p.is_available())
            .collect();

        universal_packages.sort_by_key(|p| p.manager.priority());
        universal_packages.first().copied()
    }

    /// Generate install hints for manual installation.
    ///
    /// Returns a string listing all possible installation methods.
    /// On immutable systems, filters out native package managers (pacman, apt, dnf, etc.)
    /// and only shows universal managers like Flatpak.
    pub fn install_hint(&self) -> String {
        self.install_hint_for(&OperatingSystem::detect())
    }

    fn install_hint_for(&self, os: &OperatingSystem) -> String {
        let is_immutable = os.is_immutable();

        let hints: Vec<String> = self
            .packages
            .iter()
            .filter(|p| {
                if is_immutable {
                    p.manager.is_universal() && p.manager.is_available()
                } else {
                    true
                }
            })
            .map(|p| p.install_hint())
            .collect();

        if hints.is_empty() {
            format!("Install `{}`", self.name)
        } else {
            format!("Try one of:\n{}", hints.join("\n"))
        }
    }

    /// Ensure this dependency is installed, prompting the user if needed.
    ///
    /// For installing multiple dependencies at once with a single prompt,
    /// use [`ensure_all`] instead.
    pub fn ensure(&'static self) -> anyhow::Result<InstallResult> {
        ensure_all(&[self])
    }
}

/// Ensure multiple dependencies are installed with a single confirmation prompt.
///
/// Groups packages by manager and installs them efficiently in batches.
/// Only shows one prompt for all packages.
///
/// # Example
///
/// ```ignore
/// use crate::common::package::{ensure_all, InstallResult};
///
/// match ensure_all(&[&FIREFOX, &PLAYERCTL, &MPV])? {
///     InstallResult::Installed | InstallResult::AlreadyInstalled => {
///         // All dependencies ready
///     }
///     InstallResult::Declined => return Ok(()),
///     InstallResult::NotAvailable { name, hint } => {
///         eprintln!("{} is not available: {}", name, hint);
///     }
///     InstallResult::Failed { reason } => {
///         eprintln!("Installation failed: {}", reason);
///     }
/// }
/// ```
pub fn ensure_all(deps: &[&'static Dependency]) -> anyhow::Result<InstallResult> {
    ensure_all_with(deps, super::batch::Confirmation::Prompt)
}

/// Like [`ensure_all`], but installs without asking.
///
/// Only for a host that is throwaway — see
/// [`batch::Confirmation::Auto`]. On a machine the user is still logged into,
/// installing a package is a change to their system and must be offered.
pub fn ensure_all_auto(deps: &[&'static Dependency]) -> anyhow::Result<InstallResult> {
    ensure_all_with(deps, super::batch::Confirmation::Auto)
}

fn ensure_all_with(
    deps: &[&'static Dependency],
    confirmation: super::batch::Confirmation,
) -> anyhow::Result<InstallResult> {
    use super::batch::InstallBatch;

    // Installation tests may spawn subprocesses. Snapshot them once for the
    // planning phase, then refresh only after an installation attempt.
    let installed = deps
        .iter()
        .map(|dependency| dependency.is_installed())
        .collect::<Vec<_>>();
    if installed.iter().all(|installed| *installed) {
        return Ok(InstallResult::AlreadyInstalled);
    }

    // Build the batch. On immutable systems get_best_package() skips native
    // managers and selects available universal managers such as Flatpak.
    let mut batch = InstallBatch::new();
    let mut not_available = Vec::new();

    for (dep, installed) in deps.iter().zip(installed) {
        if installed {
            continue;
        }
        match dep.get_best_package() {
            Some(package) => batch.add_resolved(dep, package),
            None => not_available.push((dep.name, dep.install_hint())),
        }
    }

    // Report unavailable packages
    if !not_available.is_empty() {
        let (name, hint) = not_available.first().unwrap();
        if batch.is_empty() {
            return Ok(InstallResult::NotAvailable {
                name: name.to_string(),
                hint: hint.clone(),
            });
        }
        // Show warning but continue with installable packages
        let warning = format!(
            "Some packages are unavailable:\n{}",
            not_available
                .iter()
                .map(|(n, _)| format!("  • {}", n))
                .collect::<Vec<_>>()
                .join("\n")
        );
        if confirmation == super::batch::Confirmation::Auto {
            eprintln!("{warning}");
        } else {
            crate::menu_utils::FzfWrapper::builder()
                .message(warning)
                .title("Warning")
                .message_dialog()?;
        }
    }

    if batch.is_empty() {
        return Ok(InstallResult::AlreadyInstalled);
    }

    // One decision for the whole batch, or none at all on a throwaway host.
    if !batch.confirm(confirmation)? {
        return Ok(InstallResult::Declined);
    }

    // Execute batched installation
    match batch.execute(confirmation) {
        Ok(false) => Ok(InstallResult::Declined),
        Ok(true) => {
            // Verify installation
            let all_installed = deps
                .iter()
                .all(|d| d.is_installed() || d.get_best_package().is_none());
            if all_installed {
                Ok(InstallResult::Installed)
            } else {
                Ok(InstallResult::Failed {
                    reason: "Some packages failed to install".to_string(),
                })
            }
        }
        Err(e) => Ok(InstallResult::Failed {
            reason: e.to_string(),
        }),
    }
}

/// Result of attempting to install dependencies.
#[derive(Debug, Clone, PartialEq)]
pub enum InstallResult {
    /// All dependencies were already installed.
    AlreadyInstalled,
    /// All dependencies were successfully installed.
    Installed,
    /// User declined the installation.
    Declined,
    /// No package available for this system.
    NotAvailable { name: String, hint: String },
    /// Installation failed.
    Failed { reason: String },
}

impl InstallResult {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::AlreadyInstalled | Self::Installed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::package::PackageManager;

    #[test]
    fn alpine_and_postmarketos_select_native_tool_packages() {
        use crate::{assist::deps, common::deps as common, video::deps as video};

        // These names differ from the command, or have a universal fallback
        // that must not take precedence over the native APK package.
        let cases = [
            (&deps::QRENCODE, "libqrencode-tools"),
            (&deps::XRANDR, "xrandr"),
            (&deps::TESSERACT, "tesseract-ocr-data-eng"),
            (&deps::FLAMESHOT, "flameshot"),
            (&deps::MPV, "mpv"),
            (&common::CFDISK, "cfdisk"),
            (&common::NTFSPROGS, "ntfs-3g-progs"),
            (&common::DELTA, "delta"),
            (&video::PANDOC, "pandoc-cli"),
            (&video::YT_DLP, "yt-dlp"),
        ];
        for os in [OperatingSystem::Alpine, OperatingSystem::PostmarketOS] {
            for (dependency, name) in cases {
                let package = dependency.get_best_package_for(&os).unwrap();
                assert_eq!(
                    package.manager,
                    PackageManager::Apk,
                    "{} on {os}",
                    dependency.name
                );
                assert_eq!(package.package_name, name);
            }
        }
    }

    // Static test data - must be 'static for Dependency struct
    static TEST_PACKAGES: &[PackageDefinition] = &[
        PackageDefinition {
            package_name: "test-pkg",
            manager: PackageManager::Pacman,
            distros: None,
        },
        PackageDefinition {
            package_name: "test-pkg",
            manager: PackageManager::Apt,
            distros: None,
        },
        PackageDefinition {
            package_name: "test-pkg",
            manager: PackageManager::Flatpak,
            distros: None,
        },
    ];

    static TEST_TESTS: &[DependencyProbe] = &[DependencyProbe::WhichSucceeds("test-pkg-binary")];

    static TEST_DEPENDENCY: Dependency = Dependency {
        name: "test-pkg",
        packages: TEST_PACKAGES,
        probes: TEST_TESTS,
    };

    #[test]
    fn test_install_hint() {
        let mutable_hint = TEST_DEPENDENCY.install_hint_for(&OperatingSystem::Arch);
        assert!(mutable_hint.contains("pacman -S test-pkg"));
        assert!(mutable_hint.contains("apt install test-pkg"));
        assert!(mutable_hint.contains("flatpak install flathub test-pkg"));

        let immutable_hint = TEST_DEPENDENCY.install_hint_for(&OperatingSystem::SteamOS);
        assert!(!immutable_hint.contains("pacman -S test-pkg"));
        assert!(!immutable_hint.contains("apt install test-pkg"));
    }

    #[test]
    fn immutable_systems_skip_native_package_candidates() {
        static PACMAN_ONLY: &[PackageDefinition] =
            &[PackageDefinition::new("test-pkg", PackageManager::Pacman)];
        static DEPENDENCY: Dependency = Dependency {
            name: "test-pkg",
            packages: PACMAN_ONLY,
            probes: &[],
        };

        assert!(
            DEPENDENCY
                .get_best_package_for(&OperatingSystem::SteamOS)
                .is_none()
        );
        assert!(
            DEPENDENCY
                .get_best_package_for(&OperatingSystem::Bazzite)
                .is_none()
        );
    }
}
