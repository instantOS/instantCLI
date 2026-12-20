//! Settings-specific package dependencies
//!
//! Dependency definitions for packages used by settings.

use crate::common::package::{Dependency, PackageDefinition, PackageManager};
use crate::common::requirements::DependencyProbe;

// Clipboard

pub static CLIPHIST: Dependency = Dependency {
    name: "cliphist",
    packages: &[PackageDefinition::new("cliphist", PackageManager::Pacman)],
    probes: &[DependencyProbe::WhichSucceeds("cliphist")],
};

// Storage

pub static UDISKIE: Dependency = Dependency {
    name: "udiskie",
    packages: &[
        PackageDefinition::new("udiskie", PackageManager::Pacman),
        PackageDefinition::new("udiskie", PackageManager::Apk),
        PackageDefinition::new("udiskie", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("udiskie")],
};

// Bluetooth

pub static BLUEZ: Dependency = Dependency {
    name: "BlueZ bluetooth daemon",
    packages: &[
        PackageDefinition::new("bluez", PackageManager::Pacman),
        PackageDefinition::new("bluez", PackageManager::Apk),
        PackageDefinition::new("bluez", PackageManager::Apt),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("bluetoothd"),
        DependencyProbe::FileExists("/usr/lib/systemd/system/bluetooth.service"),
    ],
};

pub static BLUEZ_UTILS: Dependency = Dependency {
    name: "BlueZ utilities",
    packages: &[
        PackageDefinition::new("bluez-utils", PackageManager::Pacman),
        PackageDefinition::new("bluez", PackageManager::Apk),
        PackageDefinition::new("bluez", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("bluetoothctl")],
};

// System

pub static COCKPIT: Dependency = Dependency {
    name: "Cockpit",
    packages: &[
        PackageDefinition::new("cockpit", PackageManager::Pacman),
        PackageDefinition::new("cockpit", PackageManager::Apt),
    ],
    probes: &[
        DependencyProbe::FileExists("/usr/lib/systemd/system/cockpit.socket"),
        DependencyProbe::WhichSucceeds("cockpit-bridge"),
    ],
};

pub static FASTFETCH: Dependency = Dependency {
    name: "fastfetch",
    packages: &[
        PackageDefinition::new("fastfetch", PackageManager::Pacman),
        PackageDefinition::new("fastfetch", PackageManager::Apk),
        PackageDefinition::new("fastfetch", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("fastfetch")],
};

pub use crate::common::deps::{PACMAN_CONTRIB, TOPGRADE};

pub static GNOME_FIRMWARE: Dependency = Dependency {
    name: "GNOME Firmware manager",
    packages: &[
        PackageDefinition::new("gnome-firmware", PackageManager::Pacman),
        PackageDefinition::new("gnome-firmware", PackageManager::Apk),
        PackageDefinition::new("gnome-firmware", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gnome-firmware")],
};

pub static CHROMIUM: Dependency = Dependency {
    name: "Chromium browser",
    packages: &[
        PackageDefinition::new("chromium", PackageManager::Pacman),
        PackageDefinition::new("chromium", PackageManager::Apk),
        PackageDefinition::new("chromium-browser", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("chromium")],
};

// Cockpit requires both cockpit and chromium for the browser interface
pub static COCKPIT_DEPS: &[&Dependency] = &[&COCKPIT, &CHROMIUM];

// Default Apps (apps.rs)

pub static XDG_UTILS: Dependency = Dependency {
    name: "xdg-utils",
    packages: &[
        PackageDefinition::new("xdg-utils", PackageManager::Pacman),
        PackageDefinition::new("xdg-utils", PackageManager::Apk),
        PackageDefinition::new("xdg-utils", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("xdg-open")],
};

// Network (network.rs)

pub static NM_CONNECTION_EDITOR: Dependency = Dependency {
    name: "Network connection editor",
    packages: &[
        PackageDefinition::new("nm-connection-editor", PackageManager::Pacman),
        PackageDefinition::new("network-manager-applet", PackageManager::Apk),
        PackageDefinition::new("network-manager-gnome", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("nm-connection-editor")],
};

pub static NMTUI: Dependency = Dependency {
    name: "Network Manager TUI",
    packages: &[
        PackageDefinition::new("networkmanager", PackageManager::Pacman),
        PackageDefinition::new("networkmanager-tui", PackageManager::Apk),
        PackageDefinition::new("network-manager", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("nmtui")],
};

// Appearance (appearance.rs)

pub static YAZI: Dependency = Dependency {
    name: "Yazi file manager",
    packages: &[
        PackageDefinition::new("yazi", PackageManager::Pacman),
        PackageDefinition::new("yazi", PackageManager::Apk),
        PackageDefinition::new("yazi", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("yazi")],
};

pub static YAZI_CLI: Dependency = Dependency {
    name: "Yazi CLI (`ya`)",
    packages: &[
        PackageDefinition::new("yazi", PackageManager::Pacman),
        PackageDefinition::new("yazi-cli", PackageManager::Apk),
        PackageDefinition::new("yazi", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("ya")],
};

pub static AWWW: Dependency = Dependency {
    name: "awww",
    packages: &[
        PackageDefinition::new("awww", PackageManager::Pacman),
        PackageDefinition::new("awww", PackageManager::Apk),
    ],
    probes: &[DependencyProbe::WhichSucceeds("awww")],
};

pub static HYPRPAPER: Dependency = Dependency {
    name: "hyprpaper",
    packages: &[PackageDefinition::new("hyprpaper", PackageManager::Pacman)],
    probes: &[DependencyProbe::WhichSucceeds("hyprpaper")],
};

pub static SWAYBG: Dependency = Dependency {
    name: "swaybg",
    packages: &[
        PackageDefinition::new("swaybg", PackageManager::Pacman),
        PackageDefinition::new("swaybg", PackageManager::Apk),
        PackageDefinition::new("swaybg", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("swaybg")],
};

pub static ZENITY: Dependency = Dependency {
    name: "Zenity dialogs",
    packages: &[
        PackageDefinition::new("zenity", PackageManager::Pacman),
        PackageDefinition::new("zenity", PackageManager::Apk),
        PackageDefinition::new("zenity", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("zenity")],
};

// Printer (printer.rs)

pub static CUPS: Dependency = Dependency {
    name: "CUPS print server",
    packages: &[
        PackageDefinition::new("cups", PackageManager::Pacman),
        PackageDefinition::new("cups", PackageManager::Apk),
        PackageDefinition::new("cups", PackageManager::Apt),
    ],
    probes: &[
        DependencyProbe::FileExists("/usr/bin/cupsd"),
        DependencyProbe::FileExists("/usr/sbin/cupsd"),
    ],
};

pub static CUPS_FILTERS: Dependency = Dependency {
    name: "cups-filters",
    packages: &[
        PackageDefinition::new("cups-filters", PackageManager::Pacman),
        PackageDefinition::new("cups-filters", PackageManager::Apk),
        PackageDefinition::new("cups-filters", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("cupsfilter")],
};

pub static GHOSTSCRIPT: Dependency = Dependency {
    name: "Ghostscript",
    packages: &[
        PackageDefinition::new("ghostscript", PackageManager::Pacman),
        PackageDefinition::new("ghostscript", PackageManager::Apk),
        PackageDefinition::new("ghostscript", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gs")],
};

pub static AVAHI: Dependency = Dependency {
    name: "Avahi",
    packages: &[
        PackageDefinition::new("avahi", PackageManager::Pacman),
        PackageDefinition::new("avahi", PackageManager::Apk),
        PackageDefinition::new("avahi-daemon", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("avahi-daemon")],
};

pub static SYSTEM_CONFIG_PRINTER: Dependency = Dependency {
    name: "Printer configuration utility",
    packages: &[
        PackageDefinition::new("system-config-printer", PackageManager::Pacman),
        PackageDefinition::new("system-config-printer", PackageManager::Apk),
        PackageDefinition::new("system-config-printer", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("system-config-printer")],
};

pub static NSS_MDNS: Dependency = Dependency {
    name: "nss-mdns",
    packages: &[
        PackageDefinition::new("nss-mdns", PackageManager::Pacman),
        PackageDefinition::new("libnss-mdns", PackageManager::Apt),
    ],
    probes: &[
        DependencyProbe::FileExists("/usr/lib/libnss_mdns.so.2"),
        DependencyProbe::FileExists("/usr/lib/x86_64-linux-gnu/libnss_mdns.so.2"),
    ],
};

/// All printer-related dependencies for installation
pub static PRINTER_DEPS: &[&Dependency] = &[
    &CUPS,
    &CUPS_FILTERS,
    &GHOSTSCRIPT,
    &AVAHI,
    &SYSTEM_CONFIG_PRINTER,
    &NSS_MDNS,
];

// Desktop (desktop.rs)

pub static PIPER: Dependency = Dependency {
    name: "Piper mouse configurator",
    packages: &[
        PackageDefinition::new("piper", PackageManager::Pacman),
        PackageDefinition::new("piper", PackageManager::Apk),
        PackageDefinition::new("piper", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("piper")],
};

pub static BLUEMAN: Dependency = Dependency {
    name: "Blueman",
    packages: &[
        PackageDefinition::new("blueman", PackageManager::Pacman),
        PackageDefinition::new("blueman", PackageManager::Apk),
        PackageDefinition::new("blueman", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("blueman-manager")],
};

pub static BLUETUI: Dependency = Dependency {
    name: "Bluetui",
    packages: &[
        PackageDefinition::new("bluetui", PackageManager::Pacman),
        PackageDefinition::new("bluetui", PackageManager::Apt),
        PackageDefinition::new("bluetui", PackageManager::Cargo),
    ],
    probes: &[DependencyProbe::WhichSucceeds("bluetui")],
};

// Storage (storage.rs)

pub static GNOME_DISKS: Dependency = Dependency {
    name: "GNOME Disks",
    packages: &[
        PackageDefinition::new("gnome-disk-utility", PackageManager::Pacman),
        PackageDefinition::new("gnome-disk-utility", PackageManager::Apk),
        PackageDefinition::new("gnome-disk-utility", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gnome-disks")],
};

pub static GPARTED: Dependency = Dependency {
    name: "GParted",
    packages: &[
        PackageDefinition::new("gparted", PackageManager::Pacman),
        PackageDefinition::new("gparted", PackageManager::Apk),
        PackageDefinition::new("gparted", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gparted")],
};

// Audio (wiremix.rs)

pub static WIREMIX: Dependency = Dependency {
    name: "Wiremix",
    packages: &[PackageDefinition::new("wiremix", PackageManager::Pacman)],
    probes: &[DependencyProbe::WhichSucceeds("wiremix")],
};

// Flatpak

pub static FLATPAK: Dependency = Dependency {
    name: "Flatpak",
    packages: &[
        PackageDefinition::new("flatpak", PackageManager::Pacman),
        PackageDefinition::new("flatpak", PackageManager::Apk),
        PackageDefinition::new("flatpak", PackageManager::Apt),
    ],
    probes: &[DependencyProbe::WhichSucceeds("flatpak")],
};

// AppImages

pub static GEARLEVER: Dependency = Dependency {
    name: "Gear Lever",
    packages: &[PackageDefinition::new(
        "it.mijorus.gearlever",
        PackageManager::Flatpak,
    )],
    probes: &[DependencyProbe::CommandSucceeds {
        program: "flatpak",
        args: &["info", "it.mijorus.gearlever"],
    }],
};
