//! Macros for defining packages and dependencies.

/// Macro to create a `Dependency` with minimal boilerplate.
///
/// # Examples
///
/// ```ignore
/// // Simple package with same name on Pacman and Apt
/// dep!(FIREFOX, "Firefox", "firefox");
///
/// // Package with different names
/// dep!(CHROMIUM, "Chromium", pacman: "chromium", apt: "chromium-browser");
///
/// // With Flatpak fallback
/// dep!(FIREFOX, "Firefox", "firefox", flatpak: "org.mozilla.firefox");
///
/// // With custom test
/// dep!(LIBNOTIFY, "libnotify", pacman: "libnotify", apt: "libnotify-bin", test: which("notify-send"));
/// ```
#[macro_export]
macro_rules! dep {
    // Explicit APK mapping: package names are verified rather than inferred
    // from another distribution, where names and availability may differ.
    ($name:ident, $display:expr, $pkg:expr, apk: $apk:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pkg),
                    $crate::common::package::PackageDefinition::apt($pkg),
                    $crate::common::package::PackageDefinition::apk($apk),
                ],
                probes: &[$crate::common::requirements::DependencyProbe::WhichSucceeds($pkg)],
            };
    };

    // Simple: same package name for pacman and apt
    ($name:ident, $display:expr, $pkg:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pkg),
                    $crate::common::package::PackageDefinition::apt($pkg),
                ],
                probes: &[$crate::common::requirements::DependencyProbe::WhichSucceeds($pkg)],
            };
    };

    // With description
    ($name:ident, $display:expr, $pkg:expr, $desc:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pkg),
                    $crate::common::package::PackageDefinition::apt($pkg),
                ],
                probes: &[$crate::common::requirements::DependencyProbe::WhichSucceeds($pkg)],
            };
    };

    // Different package names for pacman and apt
    ($name:ident, $display:expr, pacman: $pacman:expr, apt: $apt:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pacman),
                    $crate::common::package::PackageDefinition::apt($apt),
                ],
                probes: &[$crate::common::requirements::DependencyProbe::WhichSucceeds($pacman)],
            };
    };

    // Different package names with custom binary test
    ($name:ident, $display:expr, pacman: $pacman:expr, apt: $apt:expr, test: $bin:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pacman),
                    $crate::common::package::PackageDefinition::apt($apt),
                ],
                probes: &[$crate::common::requirements::DependencyProbe::WhichSucceeds($bin)],
            };
    };

    // With Flatpak fallback
    ($name:ident, $display:expr, $pkg:expr, flatpak: $flatpak:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pkg),
                    $crate::common::package::PackageDefinition::apt($pkg),
                    $crate::common::package::PackageDefinition::flatpak($flatpak),
                ],
                probes: &[
                    $crate::common::requirements::DependencyProbe::WhichSucceeds($pkg),
                    $crate::common::requirements::DependencyProbe::FlatpakApp {
                        app_id: $flatpak,
                        command: None,
                    },
                ],
            };
    };

    // Pacman only with Cargo fallback
    ($name:ident, $display:expr, pacman: $pacman:expr, cargo: $cargo:expr) => {
        pub static $name: $crate::common::package::Dependency =
            $crate::common::package::Dependency {
                name: $display,
                packages: &[
                    $crate::common::package::PackageDefinition::pacman($pacman),
                    $crate::common::package::PackageDefinition::cargo($cargo),
                ],
                probes: &[$crate::common::requirements::DependencyProbe::WhichSucceeds($pacman)],
            };
    };
}
