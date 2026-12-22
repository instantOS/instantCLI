//! Unified package management system for multi-distro support.
//!
//! A [`Dependency`] can be satisfied by packages from several [`PackageManager`]s.
//!
//! # Priority
//!
//! Package managers are tried in this order:
//! 1. Native package managers - highest priority
//! 2. Flatpak and Snap - prebuilt, sandboxed
//! 3. Mise - per-user prebuilt CLI tools
//! 4. AUR - compiles from source
//! 5. Cargo - compiles from source, most resource intensive
//!
//! See [`Dependency`] for an example and `dep!` for concise definitions.

mod batch;
mod definition;
mod dependency;
mod environment;
mod install;
mod macros;
mod manager;
mod optional;
mod pacman_local_db;
mod removal;
mod transaction;

pub use crate::common::requirements::ResolvedCommand;
#[allow(unused_imports)] // Re-exported as part of the structured package model.
pub use definition::PackageSpec;
pub use definition::{MiseBackend, MiseTool, PackageDefinition};
pub use dependency::{
    Dependency, EnsureOutcome, InstallResult, ensure_all, ensure_all_auto,
    expose_dependency_commands,
};
pub use environment::hydrate_process_path;
pub use install::{install_package_names, uninstall_packages};
pub(crate) use manager::mise_binary;
pub use manager::{PackageManager, detect_aur_helper};
pub use optional::{OptionalDependencyOutcome, OptionalDependencyQuestion, ensure_optional};
pub(crate) use pacman_local_db::{PacmanInstalledPackage, pacman_installed_packages};
pub use removal::removal_cascade;
pub use transaction::PackageDatabaseLocked;
