//! Package dependencies for assist actions.
//!
//! These are the new-style `Dependency` definitions using the unified
//! package management system.

use crate::common::package::{Dependency, PackageDefinition};
use crate::common::requirements::DependencyProbe;

// =============================================================================
// Package Definitions using new Dependency format
// =============================================================================

/// Yazi file manager, used by the wallpaper "set from file" picker.
pub use crate::settings::deps::{YAZI, YAZI_CLI};

/// Playerctl - MPRIS media player controller
pub static PLAYERCTL: Dependency = Dependency {
    name: "playerctl",
    packages: &[
        PackageDefinition::apk("playerctl"),
        PackageDefinition::pacman("playerctl"),
        PackageDefinition::apt("playerctl"),
        PackageDefinition::dnf("playerctl"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("playerctl")],
};

/// QR code encoder
pub static QRENCODE: Dependency = Dependency {
    name: "qrencode",
    packages: &[
        PackageDefinition::apk("libqrencode-tools"),
        PackageDefinition::pacman("qrencode"),
        PackageDefinition::apt("qrencode"),
        PackageDefinition::dnf("qrencode"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("qrencode")],
};

/// ZBar - barcode/QR code reader
pub static ZBAR: Dependency = Dependency {
    name: "zbar",
    packages: &[
        PackageDefinition::apk("zbar"),
        PackageDefinition::pacman("zbar"),
        PackageDefinition::apt("zbar-tools"),
        PackageDefinition::dnf("zbar"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("zbarimg")],
};

/// Flameshot - screenshot tool
pub static FLAMESHOT: Dependency = Dependency {
    name: "flameshot",
    packages: &[
        PackageDefinition::apk("flameshot"),
        PackageDefinition::pacman("flameshot"),
        PackageDefinition::apt("flameshot"),
        PackageDefinition::dnf("flameshot"),
        PackageDefinition::flatpak("org.flameshot.Flameshot"),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("flameshot"),
        DependencyProbe::FlatpakApp {
            app_id: "org.flameshot.Flameshot",
            command: None,
        },
    ],
};

/// pass - unix password store
pub static PASS: Dependency = Dependency {
    name: "pass",
    packages: &[
        PackageDefinition::apk("pass"),
        PackageDefinition::pacman("pass"),
        PackageDefinition::apt("pass"),
        PackageDefinition::dnf("pass"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("pass")],
};

/// gpg - backend for pass
pub static GPG: Dependency = Dependency {
    name: "gpg",
    packages: &[
        PackageDefinition::apk("gnupg"),
        PackageDefinition::pacman("gnupg"),
        PackageDefinition::apt("gnupg"),
        PackageDefinition::dnf("gnupg2"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gpg")],
};

/// mpv - minimal video player
pub static MPV: Dependency = Dependency {
    name: "mpv",
    packages: &[
        PackageDefinition::apk("mpv"),
        PackageDefinition::pacman("mpv"),
        PackageDefinition::apt("mpv"),
        PackageDefinition::dnf("mpv"),
        PackageDefinition::flatpak("io.mpv.Mpv"),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("mpv"),
        DependencyProbe::FlatpakApp {
            app_id: "io.mpv.Mpv",
            command: None,
        },
    ],
};

/// Tesseract OCR
pub static TESSERACT: Dependency = Dependency {
    name: "tesseract",
    packages: &[
        PackageDefinition::apk("tesseract-ocr-data-eng"),
        PackageDefinition::pacman("tesseract"),
        PackageDefinition::apt("tesseract-ocr"),
        PackageDefinition::dnf("tesseract"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("tesseract")],
};

/// Brightness control
pub static BRIGHTNESSCTL: Dependency = Dependency {
    name: "brightnessctl",
    packages: &[
        PackageDefinition::apk("brightnessctl"),
        PackageDefinition::pacman("brightnessctl"),
        PackageDefinition::apt("brightnessctl"),
        PackageDefinition::dnf("brightnessctl"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("brightnessctl")],
};

/// ASCII aquarium animation
pub static ASCIIQUARIUM: Dependency = Dependency {
    name: "asciiquarium",
    packages: &[
        PackageDefinition::apk("asciiquarium"),
        PackageDefinition::pacman("asciiquarium"),
        PackageDefinition::apt("asciiquarium"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("asciiquarium")],
};

/// Matrix animation
pub static CMATRIX: Dependency = Dependency {
    name: "cmatrix",
    packages: &[
        PackageDefinition::apk("cmatrix"),
        PackageDefinition::pacman("cmatrix"),
        PackageDefinition::apt("cmatrix"),
        PackageDefinition::dnf("cmatrix"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("cmatrix")],
};

/// Slurp - Wayland region selector
pub static SLURP: Dependency = Dependency {
    name: "slurp",
    packages: &[
        PackageDefinition::apk("slurp"),
        PackageDefinition::pacman("slurp"),
        PackageDefinition::apt("slurp"),
        PackageDefinition::dnf("slurp"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("slurp")],
};

/// Slop - X11 region selector
pub static SLOP: Dependency = Dependency {
    name: "slop",
    packages: &[
        PackageDefinition::apk("slop"),
        PackageDefinition::pacman("slop"),
        PackageDefinition::apt("slop"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("slop")],
};

/// Grim - Wayland screenshot tool
pub static GRIM: Dependency = Dependency {
    name: "grim",
    packages: &[
        PackageDefinition::apk("grim"),
        PackageDefinition::pacman("grim"),
        PackageDefinition::apt("grim"),
        PackageDefinition::dnf("grim"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("grim")],
};

/// wl-mirror - Wayland screen mirroring
pub static WL_MIRROR: Dependency = Dependency {
    name: "wl-mirror",
    packages: &[
        PackageDefinition::apk("wl-mirror"),
        PackageDefinition::pacman("wl-mirror"),
        PackageDefinition::apt("wl-mirror"),
        PackageDefinition::dnf("wl-mirror"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("wl-mirror")],
};

/// xrandr - X11 extension for screen configuration
pub static XRANDR: Dependency = Dependency {
    name: "xrandr",
    packages: &[
        PackageDefinition::apk("xrandr"),
        PackageDefinition::pacman("xorg-xrandr"),
        PackageDefinition::apt("x11-xserver-utils"),
        PackageDefinition::dnf("xrandr"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("xrandr")],
};

/// autorandr - Automatic X11 display configuration
pub static AUTORANDR: Dependency = Dependency {
    name: "autorandr",
    packages: &[
        PackageDefinition::apk("autorandr"),
        PackageDefinition::pacman("autorandr"),
        PackageDefinition::apt("autorandr"),
        PackageDefinition::dnf("autorandr"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("autorandr")],
};

/// ImageMagick - image manipulation
pub static IMAGEMAGICK: Dependency = Dependency {
    name: "imagemagick",
    packages: &[
        PackageDefinition::apk("imagemagick"),
        PackageDefinition::pacman("imagemagick"),
        PackageDefinition::apt("imagemagick"),
        PackageDefinition::dnf("ImageMagick"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("import")],
};

/// Wayland clipboard utilities
pub static WL_CLIPBOARD: Dependency = Dependency {
    name: "wl-clipboard",
    packages: &[
        PackageDefinition::apk("wl-clipboard"),
        PackageDefinition::pacman("wl-clipboard"),
        PackageDefinition::apt("wl-clipboard"),
        PackageDefinition::dnf("wl-clipboard"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("wl-copy")],
};

/// X11 clipboard utility
pub static XCLIP: Dependency = Dependency {
    name: "xclip",
    packages: &[
        PackageDefinition::apk("xclip"),
        PackageDefinition::pacman("xclip"),
        PackageDefinition::apt("xclip"),
        PackageDefinition::dnf("xclip"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("xclip")],
};

/// libnotify - notification library
pub static LIBNOTIFY: Dependency = Dependency {
    name: "libnotify",
    packages: &[
        PackageDefinition::apk("libnotify"),
        PackageDefinition::pacman("libnotify"),
        PackageDefinition::apt("libnotify-bin"),
        PackageDefinition::dnf("libnotify"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("notify-send")],
};

/// Hyprpicker - Hyprland color picker
pub static HYPRPICKER: Dependency = Dependency {
    name: "hyprpicker",
    packages: &[
        PackageDefinition::pacman("hyprpicker"),
        PackageDefinition::aur("hyprpicker"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("hyprpicker")],
};

/// xcolor - X11 color picker (with Cargo fallback)
pub static XCOLOR: Dependency = Dependency {
    name: "xcolor",
    packages: &[
        PackageDefinition::pacman("xcolor"),
        PackageDefinition::cargo("xcolor"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("xcolor")],
};

/// kdialog - KDE dialog utility (includes color picker)
pub static KDIALOG: Dependency = Dependency {
    name: "kdialog",
    packages: &[
        PackageDefinition::apk("kdialog"),
        PackageDefinition::pacman("kdialog"),
        PackageDefinition::dnf("kdialog"),
        PackageDefinition::apt("kdialog"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("kdialog")],
};

/// instantmenu - menu backend for instantOS tools.
pub static INSTANTMENU: Dependency = Dependency {
    name: "instantmenu",
    packages: &[
        PackageDefinition::pacman("instantmenu"),
        PackageDefinition::aur("instantmenu"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("instantmenu")],
};

/// Kooha - simple screen recorder (Flatpak only)
pub static KOOHA: Dependency = Dependency {
    name: "Kooha",
    packages: &[PackageDefinition::flatpak("io.github.seadve.Kooha")],
    probes: &[DependencyProbe::FlatpakApp {
        app_id: "io.github.seadve.Kooha",
        command: None,
    }],
};

/// wf-recorder - Wayland screen recorder
pub static WF_RECORDER: Dependency = Dependency {
    name: "wf-recorder",
    packages: &[
        PackageDefinition::apk("wf-recorder"),
        PackageDefinition::pacman("wf-recorder"),
        PackageDefinition::apt("wf-recorder"),
        PackageDefinition::dnf("wf-recorder"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("wf-recorder")],
};

/// FFmpeg - Multimedia framework
pub static FFMPEG: Dependency = Dependency {
    name: "ffmpeg",
    packages: &[
        PackageDefinition::apk("ffmpeg"),
        PackageDefinition::pacman("ffmpeg"),
        PackageDefinition::apt("ffmpeg"),
        PackageDefinition::dnf("ffmpeg"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("ffmpeg")],
};

/// feh - lightweight image viewer
pub static FEH: Dependency = Dependency {
    name: "feh",
    packages: &[
        PackageDefinition::apk("feh"),
        PackageDefinition::pacman("feh"),
        PackageDefinition::apt("feh"),
        PackageDefinition::dnf("feh"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("feh")],
};

/// figlet - ASCII art text banner generator
pub static FIGLET: Dependency = Dependency {
    name: "figlet",
    packages: &[
        PackageDefinition::apk("figlet"),
        PackageDefinition::pacman("figlet"),
        PackageDefinition::apt("figlet"),
        PackageDefinition::dnf("figlet"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("figlet")],
};
