//! Settings-specific package dependencies
//!
//! Dependency definitions for packages used by settings.

use crate::common::package::{Dependency, MiseBackend, MiseTool, PackageDefinition};
use crate::common::requirements::DependencyProbe;

// Clipboard

pub static CLIPHIST: Dependency = Dependency {
    name: "cliphist",
    packages: &[PackageDefinition::pacman("cliphist")],
    probes: &[DependencyProbe::WhichSucceeds("cliphist")],
};

// Storage

pub static UDISKIE: Dependency = Dependency {
    name: "udiskie",
    packages: &[
        PackageDefinition::pacman("udiskie"),
        PackageDefinition::apk("udiskie"),
        PackageDefinition::apt("udiskie"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("udiskie")],
};

// Bluetooth

pub static BLUEZ: Dependency = Dependency {
    name: "BlueZ bluetooth daemon",
    packages: &[
        PackageDefinition::pacman("bluez"),
        PackageDefinition::apk("bluez"),
        PackageDefinition::apt("bluez"),
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("bluetoothd"),
        DependencyProbe::FileExists("/usr/lib/systemd/system/bluetooth.service"),
    ],
};

pub static BLUEZ_UTILS: Dependency = Dependency {
    name: "BlueZ utilities",
    packages: &[
        PackageDefinition::pacman("bluez-utils"),
        PackageDefinition::apk("bluez"),
        PackageDefinition::apt("bluez"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("bluetoothctl")],
};

// System

pub static COCKPIT: Dependency = Dependency {
    name: "Cockpit",
    packages: &[
        PackageDefinition::pacman("cockpit"),
        PackageDefinition::apt("cockpit"),
    ],
    probes: &[
        DependencyProbe::FileExists("/usr/lib/systemd/system/cockpit.socket"),
        DependencyProbe::WhichSucceeds("cockpit-bridge"),
    ],
};

pub static FASTFETCH: Dependency = Dependency {
    name: "fastfetch",
    packages: &[
        PackageDefinition::pacman("fastfetch"),
        PackageDefinition::apk("fastfetch"),
        PackageDefinition::apt("fastfetch"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("fastfetch")],
};

pub use crate::common::deps::{PACMAN_CONTRIB, TOPGRADE};

pub static GNOME_FIRMWARE: Dependency = Dependency {
    name: "GNOME Firmware manager",
    packages: &[
        PackageDefinition::pacman("gnome-firmware"),
        PackageDefinition::apk("gnome-firmware"),
        PackageDefinition::apt("gnome-firmware"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gnome-firmware")],
};

pub static CHROMIUM: Dependency = Dependency {
    name: "Chromium browser",
    packages: &[
        PackageDefinition::pacman("chromium"),
        PackageDefinition::apk("chromium"),
        PackageDefinition::apt("chromium-browser"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("chromium")],
};

// Cockpit requires both cockpit and chromium for the browser interface
pub static COCKPIT_DEPS: &[&Dependency] = &[&COCKPIT, &CHROMIUM];

// Default Apps (apps.rs)

pub static XDG_UTILS: Dependency = Dependency {
    name: "xdg-utils",
    packages: &[
        PackageDefinition::pacman("xdg-utils"),
        PackageDefinition::apk("xdg-utils"),
        PackageDefinition::apt("xdg-utils"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("xdg-open")],
};

// Network (network.rs)

pub static NM_CONNECTION_EDITOR: Dependency = Dependency {
    name: "Network connection editor",
    packages: &[
        PackageDefinition::pacman("nm-connection-editor"),
        PackageDefinition::apk("network-manager-applet"),
        PackageDefinition::apt("network-manager-gnome"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("nm-connection-editor")],
};

pub static NMTUI: Dependency = Dependency {
    name: "Network Manager TUI",
    packages: &[
        PackageDefinition::pacman("networkmanager"),
        PackageDefinition::apk("networkmanager-tui"),
        PackageDefinition::apt("network-manager"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("nmtui")],
};

// Appearance (appearance.rs)

const YAZI_MISE: PackageDefinition = PackageDefinition::mise(MiseTool::new(
    "yazi",
    MiseBackend::Aqua {
        package: "sxyazi/yazi",
    },
    "26.9.1",
));

pub static YAZI: Dependency = Dependency {
    name: "Yazi file manager",
    packages: &[
        PackageDefinition::pacman("yazi"),
        PackageDefinition::apk("yazi"),
        PackageDefinition::apt("yazi"),
        YAZI_MISE,
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("yazi"),
        DependencyProbe::MiseTool { binary: "yazi" },
    ],
};

pub static YAZI_CLI: Dependency = Dependency {
    name: "Yazi CLI (`ya`)",
    packages: &[
        PackageDefinition::pacman("yazi"),
        PackageDefinition::apk("yazi-cli"),
        PackageDefinition::apt("yazi"),
        YAZI_MISE,
    ],
    probes: &[
        DependencyProbe::WhichSucceeds("ya"),
        DependencyProbe::MiseTool { binary: "ya" },
    ],
};

pub static AWWW: Dependency = Dependency {
    name: "awww",
    packages: &[
        PackageDefinition::pacman("awww"),
        PackageDefinition::apk("awww"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("awww")],
};

pub static HYPRPAPER: Dependency = Dependency {
    name: "hyprpaper",
    packages: &[PackageDefinition::pacman("hyprpaper")],
    probes: &[DependencyProbe::WhichSucceeds("hyprpaper")],
};

pub static SWAYBG: Dependency = Dependency {
    name: "swaybg",
    packages: &[
        PackageDefinition::pacman("swaybg"),
        PackageDefinition::apk("swaybg"),
        PackageDefinition::apt("swaybg"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("swaybg")],
};

pub static ZENITY: Dependency = Dependency {
    name: "Zenity dialogs",
    packages: &[
        PackageDefinition::pacman("zenity"),
        PackageDefinition::apk("zenity"),
        PackageDefinition::apt("zenity"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("zenity")],
};

// Printer (printer.rs)

pub static CUPS: Dependency = Dependency {
    name: "CUPS print server",
    packages: &[
        PackageDefinition::pacman("cups"),
        PackageDefinition::apk("cups"),
        PackageDefinition::apt("cups"),
    ],
    probes: &[
        DependencyProbe::FileExists("/usr/bin/cupsd"),
        DependencyProbe::FileExists("/usr/sbin/cupsd"),
    ],
};

pub static CUPS_FILTERS: Dependency = Dependency {
    name: "cups-filters",
    packages: &[
        PackageDefinition::pacman("cups-filters"),
        PackageDefinition::apk("cups-filters"),
        PackageDefinition::apt("cups-filters"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("cupsfilter")],
};

pub static GHOSTSCRIPT: Dependency = Dependency {
    name: "Ghostscript",
    packages: &[
        PackageDefinition::pacman("ghostscript"),
        PackageDefinition::apk("ghostscript"),
        PackageDefinition::apt("ghostscript"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gs")],
};

pub static AVAHI: Dependency = Dependency {
    name: "Avahi",
    packages: &[
        PackageDefinition::pacman("avahi"),
        PackageDefinition::apk("avahi"),
        PackageDefinition::apt("avahi-daemon"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("avahi-daemon")],
};

pub static SYSTEM_CONFIG_PRINTER: Dependency = Dependency {
    name: "Printer configuration utility",
    packages: &[
        PackageDefinition::pacman("system-config-printer"),
        PackageDefinition::apk("system-config-printer"),
        PackageDefinition::apt("system-config-printer"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("system-config-printer")],
};

pub static NSS_MDNS: Dependency = Dependency {
    name: "nss-mdns",
    packages: &[
        PackageDefinition::pacman("nss-mdns"),
        PackageDefinition::apt("libnss-mdns"),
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
        PackageDefinition::pacman("piper"),
        PackageDefinition::apk("piper"),
        PackageDefinition::apt("piper"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("piper")],
};

pub static BLUEMAN: Dependency = Dependency {
    name: "Blueman",
    packages: &[
        PackageDefinition::pacman("blueman"),
        PackageDefinition::apk("blueman"),
        PackageDefinition::apt("blueman"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("blueman-manager")],
};

pub static BLUETUI: Dependency = Dependency {
    name: "Bluetui",
    packages: &[
        PackageDefinition::pacman("bluetui"),
        PackageDefinition::apt("bluetui"),
        PackageDefinition::cargo("bluetui"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("bluetui")],
};

// Storage (storage.rs)

pub static GNOME_DISKS: Dependency = Dependency {
    name: "GNOME Disks",
    packages: &[
        PackageDefinition::pacman("gnome-disk-utility"),
        PackageDefinition::apk("gnome-disk-utility"),
        PackageDefinition::apt("gnome-disk-utility"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gnome-disks")],
};

pub static GPARTED: Dependency = Dependency {
    name: "GParted",
    packages: &[
        PackageDefinition::pacman("gparted"),
        PackageDefinition::apk("gparted"),
        PackageDefinition::apt("gparted"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("gparted")],
};

// Audio (wiremix.rs)

pub static WIREMIX: Dependency = Dependency {
    name: "Wiremix",
    packages: &[PackageDefinition::pacman("wiremix")],
    probes: &[DependencyProbe::WhichSucceeds("wiremix")],
};

// Flatpak

pub static FLATPAK: Dependency = Dependency {
    name: "Flatpak",
    packages: &[
        PackageDefinition::pacman("flatpak"),
        PackageDefinition::apk("flatpak"),
        PackageDefinition::apt("flatpak"),
    ],
    probes: &[DependencyProbe::WhichSucceeds("flatpak")],
};

// AppImages

pub static GEARLEVER: Dependency = Dependency {
    name: "Gear Lever",
    packages: &[PackageDefinition::flatpak("it.mijorus.gearlever")],
    probes: &[DependencyProbe::FlatpakApp {
        app_id: "it.mijorus.gearlever",
        command: None,
    }],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::package::PackageManager;
    use crate::common::requirements::DependencyProbe;

    #[test]
    fn yazi_and_cli_have_mise_fallbacks() {
        for (dependency, binary) in [(&YAZI, "yazi"), (&YAZI_CLI, "ya")] {
            assert!(
                dependency
                    .packages
                    .iter()
                    .any(|package| package.manager() == PackageManager::Mise)
            );
            assert!(dependency.probes.iter().any(|probe| matches!(
                probe,
                DependencyProbe::MiseTool { binary: probe_binary } if *probe_binary == binary
            )));
        }
    }
}
