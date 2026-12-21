//! Dependency - a requirement that can be satisfied by one of multiple packages.

use std::path::Path;

use super::PackageDefinition;
use crate::common::distro::OperatingSystem;
use crate::common::requirements::{DependencyProbe, ResolvedCommand};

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
/// 2. Then cross-platform managers in priority order (Flatpak → Mise → AUR → Cargo)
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
///         PackageDefinition::pacman("firefox"),
///         PackageDefinition::apt("firefox"),
///         PackageDefinition::flatpak("org.mozilla.firefox"),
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

    /// Probes used to verify the dependency and resolve a runnable command.
    ///
    /// The first successful probe decides command resolution. A dependency is
    /// installed when any probe succeeds.
    pub probes: &'static [DependencyProbe],
}

impl Dependency {
    /// Whether this dependency is already installed.
    /// Returns `true` if any probe succeeds.
    pub fn is_installed(&self) -> bool {
        self.probes.iter().any(|probe| probe.run())
    }

    /// Probe this dependency once, returning both installation state and a
    /// resolved command when a probe can provide one.
    pub fn probe(&self) -> DependencyState {
        let wants_command = self.probes.iter().any(|probe| probe.can_resolve_command());
        let mut installed = false;
        for probe in self.probes {
            let result = probe.probe();
            if !result.installed {
                continue;
            }
            installed = true;
            if let Some(command) = result.command {
                return DependencyState {
                    installed: true,
                    command: Some(command),
                };
            }
            if !wants_command {
                break;
            }
        }
        DependencyState {
            installed,
            command: None,
        }
    }

    /// The best package to install on the current system.
    /// Returns `None` if no suitable package is found.
    ///
    /// Selection algorithm:
    /// 1. On mutable systems, try the native package manager first.
    /// 2. Then try universal package managers in priority order.
    pub fn get_best_package(&self) -> Option<&PackageDefinition> {
        self.get_best_package_for(&OperatingSystem::detect())
    }

    fn get_best_package_for(&self, current_os: &OperatingSystem) -> Option<&PackageDefinition> {
        // Native package managers cannot modify immutable systems reliably.
        if !current_os.is_immutable()
            && let Some(manager) = current_os.native_package_manager()
        {
            for pkg in self.packages {
                if pkg.manager() == manager && pkg.applies_to(current_os) {
                    return Some(pkg);
                }
            }
        }

        // Universal package managers in priority order.
        let mut universal_packages: Vec<_> = self
            .packages
            .iter()
            .filter(|p| {
                p.manager().is_universal()
                    && (!current_os.is_immutable() || p.manager().supports_immutable_system())
                    && p.is_available()
                    && p.applies_to(current_os)
            })
            .collect();

        universal_packages.sort_by_key(|p| p.manager().priority());
        universal_packages.first().copied()
    }

    /// Generate install hints for manual installation.
    ///
    /// Returns a string listing all possible installation methods.
    /// On immutable systems, filters to available universal managers.
    pub fn install_hint(&self) -> String {
        self.install_hint_for(&OperatingSystem::detect())
    }

    fn install_hint_for(&self, os: &OperatingSystem) -> String {
        let is_immutable = os.is_immutable();

        let hints: Vec<String> = self
            .packages
            .iter()
            .filter(|p| {
                if !p.applies_to(os) {
                    return false;
                }
                if is_immutable {
                    p.manager().supports_immutable_system() && p.manager().is_available()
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
    /// The returned outcome includes the resolved command from the same probe
    /// pass, so callers do not need to probe the dependency again.
    ///
    /// For installing multiple dependencies at once with a single prompt,
    /// use [`ensure_all`] instead.
    pub fn ensure(&'static self) -> anyhow::Result<EnsureOutcome> {
        ensure_all(&[self])
    }
}

/// Probe result for one dependency, including an optional resolved command.
#[derive(Debug, Clone, Default)]
pub struct DependencyState {
    pub installed: bool,
    pub command: Option<ResolvedCommand>,
}

/// Result of ensuring one or more dependencies.
///
/// Besides the installation status, this retains the probe results from the
/// ensure pass so callers can resolve a tool command without probing again.
#[derive(Debug, Clone)]
pub struct EnsureOutcome {
    pub result: InstallResult,
    entries: Vec<(&'static Dependency, DependencyState)>,
}

/// Prepend `directory` to the process PATH when it is not already listed.
fn prepend_process_path(directory: &Path) -> anyhow::Result<()> {
    if directory.as_os_str().is_empty() {
        return Ok(());
    }

    let current = std::env::var_os("PATH");
    if let Some(current) = current.as_deref()
        && std::env::split_paths(current).any(|entry| entry == directory)
    {
        return Ok(());
    }

    let mut entries = vec![directory.to_path_buf()];
    if let Some(current) = current {
        entries.extend(std::env::split_paths(&current));
    }
    let path = std::env::join_paths(entries)?;
    // SAFETY: INS is a single-threaded CLI process and dependency resolution
    // happens before child tools are spawned. Existing PATH entries stay in
    // order; only previously unreachable tool directories are prepended.
    unsafe { std::env::set_var("PATH", path) };
    Ok(())
}

fn expose_program_path(program: &Path) -> anyhow::Result<()> {
    if let Some(directory) = program.parent() {
        prepend_process_path(directory)?;
    }
    Ok(())
}

impl EnsureOutcome {
    fn new(
        result: InstallResult,
        deps: &[&'static Dependency],
        states: Vec<DependencyState>,
    ) -> Self {
        Self {
            result,
            entries: deps.iter().copied().zip(states).collect(),
        }
    }

    /// Check readiness without prompting, including after an external install.
    pub fn probe_installed(deps: &[&'static Dependency]) -> Option<Self> {
        let states: Vec<_> = deps.iter().map(|d| d.probe()).collect();
        states
            .iter()
            .all(|state| state.installed)
            .then(|| Self::new(InstallResult::AlreadyInstalled, deps, states))
    }

    pub fn all_installed(&self) -> bool {
        self.entries.iter().all(|(_, state)| state.installed)
    }

    pub fn is_available(&self) -> bool {
        self.result.is_available()
    }

    fn find(&self, dependency: &'static Dependency) -> Option<&DependencyState> {
        self.entries
            .iter()
            .find(|(candidate, _)| std::ptr::eq(*candidate, dependency))
            .map(|(_, state)| state)
    }

    /// Look up the same static dependency instance passed to `ensure_all`.
    pub fn command(&self, dependency: &'static Dependency) -> Option<&ResolvedCommand> {
        self.find(dependency)
            .and_then(|state| state.command.as_ref())
    }

    /// Prepend directories of resolved commands to the process PATH when they
    /// are not already listed.
    ///
    /// This mirrors the AppImage's `AppRun` PATH setup so tools resolved
    /// through MISE are available to later bare-name invocations in the same
    /// process.
    pub fn expose_resolved_commands(&self) -> anyhow::Result<()> {
        for (_, state) in &self.entries {
            if let Some(command) = &state.command {
                expose_program_path(command.program())?;
            }
        }
        Ok(())
    }
}

/// Probe dependencies and expose any resolved commands to the process PATH
/// without installing anything.
///
/// Useful for code paths that skip `ensure_all` because a dependency is
/// already installed, or for previews that invoke a tool directly.
pub fn expose_dependency_commands(deps: &[&'static Dependency]) -> anyhow::Result<()> {
    for dependency in deps {
        let state = dependency.probe();
        if let Some(command) = state.command {
            expose_program_path(command.program())?;
        }
    }
    Ok(())
}

/// Ensure multiple dependencies are installed with a single confirmation prompt.
///
/// Groups packages by manager and installs them efficiently in batches.
/// Only shows one prompt for all packages. The returned outcome retains the
/// probe results so commands can be resolved without another probe pass.
///
/// # Example
///
/// ```ignore
/// use crate::common::package::{ensure_all, InstallResult};
///
/// let outcome = ensure_all(&[&FIREFOX, &PLAYERCTL, &MPV])?;
/// match &outcome.result {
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
pub fn ensure_all(deps: &[&'static Dependency]) -> anyhow::Result<EnsureOutcome> {
    ensure_all_with(deps, super::batch::Confirmation::Prompt)
}

/// Like [`ensure_all`], but installs without asking.
///
/// Only for a host that is throwaway — see
/// [`batch::Confirmation::Auto`]. On a machine the user is still logged into,
/// installing a package is a change to their system and must be offered.
pub fn ensure_all_auto(deps: &[&'static Dependency]) -> anyhow::Result<EnsureOutcome> {
    ensure_all_with(deps, super::batch::Confirmation::Auto)
}

fn ensure_all_with(
    deps: &[&'static Dependency],
    confirmation: super::batch::Confirmation,
) -> anyhow::Result<EnsureOutcome> {
    let outcome = ensure_all_inner(deps, confirmation)?;
    if outcome.is_available() {
        outcome.expose_resolved_commands()?;
    }
    Ok(outcome)
}

fn ensure_all_inner(
    deps: &[&'static Dependency],
    confirmation: super::batch::Confirmation,
) -> anyhow::Result<EnsureOutcome> {
    use super::batch::InstallBatch;

    // Probes may spawn subprocesses. Probe each dependency once for planning
    // and keep the results for command resolution after ensure completes.
    let mut states: Vec<DependencyState> =
        deps.iter().map(|dependency| dependency.probe()).collect();
    if states.iter().all(|state| state.installed) {
        return Ok(EnsureOutcome::new(
            InstallResult::AlreadyInstalled,
            deps,
            states,
        ));
    }

    // Build the batch. On immutable systems get_best_package() skips native
    // managers and selects available universal managers such as Flatpak.
    let mut batch = InstallBatch::new();
    let mut not_available = Vec::new();

    for (dep, state) in deps.iter().zip(&states) {
        if state.installed {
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
            return Ok(EnsureOutcome::new(
                InstallResult::NotAvailable {
                    name: name.to_string(),
                    hint: hint.clone(),
                },
                deps,
                states,
            ));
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
        return Ok(EnsureOutcome::new(
            InstallResult::AlreadyInstalled,
            deps,
            states,
        ));
    }

    // One decision for the whole batch, or none at all on a throwaway host.
    if !batch.confirm(confirmation)? {
        return Ok(EnsureOutcome::new(InstallResult::Declined, deps, states));
    }

    // Execute batched installation
    match batch.execute(confirmation) {
        Ok(false) => Ok(EnsureOutcome::new(InstallResult::Declined, deps, states)),
        Ok(true) => {
            // Refresh only the dependencies that were missing before install.
            for (index, dep) in deps.iter().enumerate() {
                if !states[index].installed {
                    states[index] = dep.probe();
                }
            }
            let all_installed = deps
                .iter()
                .enumerate()
                .all(|(index, d)| states[index].installed || d.get_best_package().is_none());
            let result = if all_installed {
                InstallResult::Installed
            } else {
                InstallResult::Failed {
                    reason: "Some packages failed to install".to_string(),
                }
            };
            Ok(EnsureOutcome::new(result, deps, states))
        }
        Err(e) => Ok(EnsureOutcome::new(
            InstallResult::Failed {
                reason: e.to_string(),
            },
            deps,
            states,
        )),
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
                    package.manager(),
                    PackageManager::Apk,
                    "{} on {os}",
                    dependency.name
                );
                assert_eq!(package.package_name(), name);
            }
        }
    }

    // Static test data - must be 'static for Dependency struct
    static TEST_PACKAGES: &[PackageDefinition] = &[
        PackageDefinition::pacman("test-pkg"),
        PackageDefinition::apt("test-pkg"),
        PackageDefinition::flatpak("test-pkg"),
    ];

    static TEST_PROBES: &[DependencyProbe] = &[DependencyProbe::WhichSucceeds("test-pkg-binary")];

    static TEST_DEPENDENCY: Dependency = Dependency {
        name: "test-pkg",
        packages: TEST_PACKAGES,
        probes: TEST_PROBES,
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
    fn install_hints_respect_distro_filters() {
        static RESTRICTED: &[PackageDefinition] = &[PackageDefinition::flatpak("org.example.Tool")
            .with_distros(&[OperatingSystem::SteamOS])];
        static DEPENDENCY: Dependency = Dependency {
            name: "tool",
            packages: RESTRICTED,
            probes: &[],
        };

        let arch_hint = DEPENDENCY.install_hint_for(&OperatingSystem::Arch);
        assert!(!arch_hint.contains("flatpak install"));
        assert_eq!(arch_hint, "Install `tool`");
    }

    #[test]
    fn immutable_systems_skip_native_package_candidates() {
        static PACMAN_ONLY: &[PackageDefinition] = &[PackageDefinition::pacman("test-pkg")];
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

    #[test]
    #[serial_test::serial]
    fn ensure_exposes_mise_resolved_command_directories_on_path() {
        let temp = tempfile::tempdir().unwrap();
        let bin_dir = temp.path().join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let tool_dir = temp.path().join("tool");
        std::fs::create_dir_all(&tool_dir).unwrap();
        let tool = tool_dir.join("restic");
        std::fs::write(&tool, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mise = bin_dir.join("mise");
        std::fs::write(
            &mise,
            format!(
                "#!/bin/sh\nif [ \"$1\" = which ]; then echo '{}'; exit 0; fi\nexit 1\n",
                tool.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&mise, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        static PROBES: &[DependencyProbe] = &[
            DependencyProbe::WhichSucceeds("restic"),
            DependencyProbe::MiseTool { binary: "restic" },
        ];
        static DEPENDENCY: Dependency = Dependency {
            name: "restic",
            packages: &[],
            probes: PROBES,
        };

        let _path = crate::dot::test_util::EnvGuard::set("PATH", &bin_dir);
        let _home = crate::dot::test_util::EnvGuard::set("HOME", temp.path());

        let outcome = DEPENDENCY.ensure().unwrap();
        assert!(outcome.is_available());
        let path = std::env::var_os("PATH").unwrap();
        let first = std::env::split_paths(&path).next().unwrap();
        assert_eq!(first, tool_dir);
    }

    #[test]
    fn probe_resolves_command_after_installed_check() {
        static PROBES: &[DependencyProbe] = &[
            DependencyProbe::FileExists("/bin/sh"),
            DependencyProbe::WhichSucceeds("sh"),
        ];
        static DEPENDENCY: Dependency = Dependency {
            name: "shell",
            packages: &[],
            probes: PROBES,
        };

        let outcome = DEPENDENCY.ensure().unwrap();

        assert!(outcome.is_available());
        let command = outcome.command(&DEPENDENCY).unwrap();
        assert!(command.program().ends_with("sh"));
    }
}
