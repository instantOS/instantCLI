//! Package dependencies for the video pipeline.
//!
//! These use the unified `Dependency` system so `ins video setup` can check
//! and offer to install system tools that are invoked at render time but were
//! previously never verified.

use crate::common::package::{Dependency, PackageDefinition};
use crate::common::requirements::DependencyProbe;

/// yt-dlp — downloads music from URLs referenced in music blocks.
pub static YT_DLP: Dependency = Dependency {
    name: "yt-dlp",
    packages: &[
        PackageDefinition::apk("yt-dlp"),
        PackageDefinition::pacman("yt-dlp"),
        PackageDefinition::apt("yt-dlp"),
        PackageDefinition::dnf("yt-dlp"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("yt-dlp")],
};

/// chromium — headless screenshot engine for slide generation.
pub static CHROMIUM: Dependency = Dependency {
    name: "chromium",
    packages: &[
        PackageDefinition::apk("chromium"),
        PackageDefinition::pacman("chromium"),
        PackageDefinition::apt("chromium"),
        PackageDefinition::dnf("chromium"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("chromium")],
};

/// pandoc — renders markdown slides to HTML before chromium captures them.
pub static PANDOC: Dependency = Dependency {
    name: "pandoc",
    packages: &[
        PackageDefinition::apk("pandoc-cli"),
        PackageDefinition::pacman("pandoc"),
        PackageDefinition::apt("pandoc"),
        PackageDefinition::dnf("pandoc"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("pandoc")],
};

/// mpv — real-time preview during rendering.
pub static MPV: Dependency = Dependency {
    name: "mpv",
    packages: &[
        PackageDefinition::apk("mpv"),
        PackageDefinition::pacman("mpv"),
        PackageDefinition::apt("mpv"),
        PackageDefinition::dnf("mpv"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("mpv")],
};

/// All external tools the video pipeline may invoke, in priority order.
pub static ALL: &[&Dependency] = &[&YT_DLP, &CHROMIUM, &PANDOC, &MPV];
