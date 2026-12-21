use crate::common::package::{Dependency, EnsureOutcome};
use crate::ui::prelude::NerdFont;

use super::actions;
use super::deps;

use deps::*;

#[derive(Debug, Clone)]
pub enum AssistEntry {
    Action(AssistAction),
    Group(AssistGroup),
}

#[derive(Debug, Clone)]
pub struct AssistAction {
    pub key: char,
    pub description: &'static str,
    pub icon: NerdFont,
    pub dependencies: &'static [&'static Dependency],
    pub execute: fn(&EnsureOutcome) -> anyhow::Result<()>,
}

#[derive(Debug, Clone)]
pub struct AssistGroup {
    pub key: char,
    pub description: &'static str,
    pub icon: NerdFont,
    pub children: &'static [AssistEntry],
}

pub const ASSISTS: &[AssistEntry] = &[
    AssistEntry::Action(AssistAction {
        key: 'h',
        description: "Help: Show all available assists",
        icon: NerdFont::Question,
        dependencies: &[],
        execute: |_| actions::help::show_help(),
    }),
    AssistEntry::Group(AssistGroup {
        key: 'i',
        description: "Info: AI assistants, documentation, and man pages",
        icon: NerdFont::Info,
        children: &[
            AssistEntry::Action(AssistAction {
                key: 'a',
                description: "Ask Claude: Ask Claude AI about clipboard content",
                icon: NerdFont::Lightbulb,
                dependencies: &[],
                execute: |_| actions::ai::ask_claude(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'c',
                description: "Ask ChatGPT: Ask ChatGPT about clipboard content",
                icon: NerdFont::Lightbulb,
                dependencies: &[],
                execute: |_| actions::ai::ask_chatgpt(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'd',
                description: "Documentation: Open instantOS documentation",
                icon: NerdFont::Globe,
                dependencies: &[],
                execute: |_| actions::docs::open_docs(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'g',
                description: "Ask Gemini: Ask Google Gemini about clipboard content",
                icon: NerdFont::Lightbulb,
                dependencies: &[],
                execute: |_| actions::ai::ask_gemini(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'k',
                description: "Keyhelp: Explore and search instantWM keybinds",
                icon: NerdFont::Keyboard,
                dependencies: &[],
                execute: |_| actions::keyhelp::open_keyhelp(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'm',
                description: "Man Pages: Search and view man pages",
                icon: NerdFont::FileText,
                dependencies: &[],
                execute: |_| actions::man::search_man_pages(),
            }),
        ],
    }),
    AssistEntry::Action(AssistAction {
        key: 'b',
        description: "Brightness: Adjust display brightness",
        icon: NerdFont::Monitor,
        dependencies: &[&BRIGHTNESSCTL],
        execute: |_| actions::system::brightness(),
    }),
    AssistEntry::Group(AssistGroup {
        key: 'j',
        description: "Jokes: Quick fun assists",
        icon: NerdFont::Star,
        children: &[
            AssistEntry::Action(AssistAction {
                key: 'b',
                description: "Bruh: Display a bruh moment",
                icon: NerdFont::Frown,
                dependencies: &[&MPV],
                execute: actions::joke::bruh,
            }),
            AssistEntry::Action(AssistAction {
                key: 'c',
                description: "CMatrix: Run the Matrix rain",
                icon: NerdFont::Waves,
                dependencies: &[&CMATRIX],
                execute: |_| actions::joke::cmatrix(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'q',
                description: "Asciiquarium: Launch the terminal aquarium",
                icon: NerdFont::FishBowl,
                dependencies: &[&ASCIIQUARIUM],
                execute: |_| actions::joke::asciiquarium(),
            }),
        ],
    }),
    AssistEntry::Action(AssistAction {
        key: 'c',
        description: "Caffeine: Keep system awake",
        icon: NerdFont::Coffee,
        dependencies: &[&FIGLET],
        execute: |_| actions::system::caffeine(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'a',
        description: "Volume: Adjust audio volume",
        icon: NerdFont::VolumeUp,
        dependencies: &[],
        execute: |_| actions::system::volume(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'm',
        description: "Music: Play/pause music",
        icon: NerdFont::Music,
        dependencies: &[&PLAYERCTL],
        execute: |_| actions::media::music(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'p',
        description: "Password Manager: Open password manager",
        icon: NerdFont::ClosedLockWithKey,
        dependencies: &[&PASS, &GPG],
        execute: |_| actions::password::open_password_manager(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'q',
        description: "QR Encode Clipboard: Generate QR code from clipboard",
        icon: NerdFont::QrCode,
        dependencies: &[&QRENCODE, &WL_CLIPBOARD, &XCLIP],
        execute: |_| actions::qr::qr_encode_clipboard(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'e',
        description: "Emoji Picker: Open emoji picker",
        icon: NerdFont::Smile,
        dependencies: &[&INSTANTMENU, &WL_CLIPBOARD, &XCLIP],
        execute: |_| actions::emoji::emoji_picker(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'k',
        description: "Color Picker: Pick color from screen",
        icon: NerdFont::Palette,
        dependencies: &[
            &HYPRPICKER,
            &XCOLOR,
            &KDIALOG,
            &IMAGEMAGICK,
            &WL_CLIPBOARD,
            &XCLIP,
            &LIBNOTIFY,
        ],
        execute: |_| actions::color_picker::pick_color(),
    }),
    AssistEntry::Action(AssistAction {
        key: 'o',
        description: "Settings: Open instantOS settings manager",
        icon: NerdFont::SettingsGear,
        dependencies: &[],
        execute: |_| actions::settings::open_settings(),
    }),
    AssistEntry::Group(AssistGroup {
        key: 's',
        description: "Screenshot: Screenshot and annotation tools",
        icon: NerdFont::Image,
        children: &[
            AssistEntry::Action(AssistAction {
                key: 'f',
                description: "Fullscreen to Pictures: Fullscreen screenshot to Pictures folder",
                icon: NerdFont::Desktop,
                dependencies: &[&GRIM, &IMAGEMAGICK],
                execute: |_| actions::screenshot::fullscreen_screenshot(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'a',
                description: "Screenshot & Annotate: Take screenshot with flameshot",
                icon: NerdFont::Edit,
                dependencies: &[&FLAMESHOT],
                execute: actions::screenshot::screenshot_annotate,
            }),
            AssistEntry::Action(AssistAction {
                key: 'c',
                description: "Screenshot to Clipboard: Capture area to clipboard",
                icon: NerdFont::Clipboard,
                dependencies: &[&SLURP, &SLOP, &GRIM, &IMAGEMAGICK, &WL_CLIPBOARD, &XCLIP],
                execute: |_| actions::screenshot::screenshot_to_clipboard(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'i',
                description: "Screenshot to Imgur: Capture area and upload to Imgur",
                icon: NerdFont::Upload,
                dependencies: &[
                    &SLURP,
                    &SLOP,
                    &GRIM,
                    &IMAGEMAGICK,
                    &WL_CLIPBOARD,
                    &XCLIP,
                    &LIBNOTIFY,
                ],
                execute: |_| actions::screenshot::screenshot_to_imgur(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'm',
                description: "Fullscreen to Clipboard: Fullscreen screenshot directly to clipboard",
                icon: NerdFont::Desktop,
                dependencies: &[&SLURP, &SLOP, &GRIM, &IMAGEMAGICK, &WL_CLIPBOARD, &XCLIP],
                execute: |_| actions::screenshot::screenshot_to_clipboard_fullscreen(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'p',
                description: "Area to Pictures: Selected area screenshot to Pictures folder",
                icon: NerdFont::FolderOpen,
                dependencies: &[&SLURP, &SLOP, &GRIM, &IMAGEMAGICK, &WL_CLIPBOARD, &XCLIP],
                execute: |_| actions::screenshot::screenshot_area_to_pictures(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'z',
                description: "Freeze Area: Pin a screenshot of the selected area in place",
                icon: NerdFont::Snowflake,
                dependencies: &[&SLURP, &SLOP, &GRIM, &IMAGEMAGICK, &FEH],
                execute: |_| actions::screenshot::screenshot_freeze(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'q',
                description: "QR Code Scanner: Scan QR code from selected area",
                icon: NerdFont::QrCode,
                dependencies: &[&SLURP, &SLOP, &GRIM, &IMAGEMAGICK, &ZBAR, &LIBNOTIFY],
                execute: |_| actions::qr::qr_scan(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'r',
                description: "OCR Text Recognition: Extract text from selected area",
                icon: NerdFont::FileText,
                dependencies: &[
                    &SLURP,
                    &SLOP,
                    &GRIM,
                    &IMAGEMAGICK,
                    &WL_CLIPBOARD,
                    &XCLIP,
                    &TESSERACT,
                    &LIBNOTIFY,
                ],
                execute: |_| actions::screenshot::screenshot_ocr(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'v',
                description: "Record Area (MP4): Screen record selected area (toggle)",
                icon: NerdFont::Video,
                dependencies: &[
                    &WF_RECORDER,
                    &FFMPEG,
                    &SLURP,
                    &SLOP,
                    &WL_CLIPBOARD,
                    &XCLIP,
                    &LIBNOTIFY,
                ],
                execute: |_| actions::screenrecord::screen_record_area(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'w',
                description: "Record Area (WebM): Smaller file, good browser support",
                icon: NerdFont::Video,
                dependencies: &[
                    &WF_RECORDER,
                    &FFMPEG,
                    &SLURP,
                    &SLOP,
                    &WL_CLIPBOARD,
                    &XCLIP,
                    &LIBNOTIFY,
                ],
                execute: |_| actions::screenrecord::screen_record_area_webm(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'g',
                description: "Record Fullscreen: Record entire screen (toggle)",
                icon: NerdFont::Desktop,
                dependencies: &[&WF_RECORDER, &FFMPEG, &WL_CLIPBOARD, &XCLIP, &LIBNOTIFY],
                execute: |_| actions::screenrecord::screen_record_fullscreen(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'k',
                description: "Kooha: Open screen recorder",
                icon: NerdFont::Video,
                dependencies: &[&KOOHA],
                execute: |_| actions::screenrecord::open_kooha(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'x',
                description: "Stop Recording: Stop current screen recording",
                icon: NerdFont::CircleStop,
                dependencies: &[&WL_CLIPBOARD, &XCLIP, &LIBNOTIFY],
                execute: |_| actions::screenrecord::stop_recording_action(),
            }),
        ],
    }),
    AssistEntry::Group(AssistGroup {
        key: 't',
        description: "Tools: System tools and tweaks",
        icon: NerdFont::Gear,
        children: &[
            AssistEntry::Action(AssistAction {
                key: 'm',
                description: "Mouse Speed: Adjust mouse sensitivity",
                icon: NerdFont::MousePointer,
                dependencies: &[],
                execute: |_| actions::mouse::mouse_speed_slider(),
            }),
            AssistEntry::Action(AssistAction {
                key: 's',
                description: "Theme Settings: Reapply non-persistent settings and wallpaper",
                icon: NerdFont::Palette,
                dependencies: &[],
                execute: |_| actions::system::theme_settings(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'w',
                description: "Screen Mirror: Mirror a display output",
                icon: NerdFont::Monitor,
                dependencies: &[&WL_MIRROR, &XRANDR, &AUTORANDR],
                execute: |_| actions::mirror::mirror_output(),
            }),
        ],
    }),
    AssistEntry::Group(AssistGroup {
        key: 'v',
        description: "Media & Audio: Playback and microphone controls",
        icon: NerdFont::Music,
        children: &[
            AssistEntry::Action(AssistAction {
                key: 'm',
                description: "Mic Mute: Toggle microphone mute",
                icon: NerdFont::MicMute,
                dependencies: &[],
                execute: |_| actions::system::mic_mute(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'c',
                description: "Control Media: Select player to play/pause",
                icon: NerdFont::Music,
                dependencies: &[&PLAYERCTL],
                execute: |_| actions::media::control_media(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'n',
                description: "Next Track: Go to next track",
                icon: NerdFont::ChevronRight,
                dependencies: &[&PLAYERCTL],
                execute: |_| actions::media::next_track(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'p',
                description: "Previous Track: Go to previous track",
                icon: NerdFont::ChevronLeft,
                dependencies: &[&PLAYERCTL],
                execute: |_| actions::media::previous_track(),
            }),
        ],
    }),
    AssistEntry::Group(AssistGroup {
        key: 'w',
        description: "Wallpaper: Set, fetch, and repair wallpapers",
        icon: NerdFont::Image,
        children: &[
            AssistEntry::Action(AssistAction {
                key: 'c',
                description: "Colored Wallpaper: Solid-color wallpaper with the instantOS logo",
                icon: NerdFont::Palette,
                dependencies: &[&IMAGEMAGICK],
                execute: |_| actions::wallpaper::colored(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'r',
                description: "Repair Wallpaper: Re-apply or regenerate a broken wallpaper",
                icon: NerdFont::Wrench,
                dependencies: &[&IMAGEMAGICK],
                execute: |_| actions::wallpaper::repair(),
            }),
            AssistEntry::Action(AssistAction {
                key: 's',
                description: "Set from File: Pick a custom image as your wallpaper",
                icon: NerdFont::FolderOpen,
                dependencies: &[&YAZI, &YAZI_CLI],
                execute: |_| actions::wallpaper::set_from_file(),
            }),
            AssistEntry::Action(AssistAction {
                key: 'w',
                description: "Random Wallpaper: Fetch a random wallpaper (wallhaven, picsum, bing, loremflickr)",
                icon: NerdFont::Refresh,
                dependencies: &[&IMAGEMAGICK],
                execute: |_| actions::wallpaper::random(),
            }),
        ],
    }),
];

impl AssistEntry {
    pub fn key(&self) -> char {
        match self {
            AssistEntry::Action(action) => action.key,
            AssistEntry::Group(group) => group.key,
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            AssistEntry::Action(action) => action.description,
            AssistEntry::Group(group) => group.description,
        }
    }
}

pub fn find_group_entries(key_sequence: &str) -> Option<&'static [AssistEntry]> {
    if key_sequence.is_empty() {
        return Some(ASSISTS);
    }

    match find_entry_in(ASSISTS, key_sequence)? {
        AssistEntry::Group(group) => Some(group.children),
        AssistEntry::Action(_) => None,
    }
}

pub fn find_action(key_sequence: &str) -> Option<&'static AssistAction> {
    match find_entry_in(ASSISTS, key_sequence)? {
        AssistEntry::Action(action) => Some(action),
        AssistEntry::Group(_) => None,
    }
}

/// Resolve a contextual help chord: `<group-path>h` opens help for that
/// group's subtree. Shared by every frontend (`run` handler, chord
/// navigator, instantmenu) so `h` means help everywhere.
pub fn contextual_help_path(key_sequence: &str) -> Option<&str> {
    let path = key_sequence.strip_suffix('h')?;
    (!path.is_empty() && find_group_entries(path).is_some()).then_some(path)
}

fn find_entry_in<'a>(entries: &'a [AssistEntry], key_sequence: &str) -> Option<&'a AssistEntry> {
    let mut entries = entries;
    let mut keys = key_sequence.chars().peekable();

    while let Some(key) = keys.next() {
        let entry = entries.iter().find(|entry| entry.key() == key)?;
        if keys.peek().is_none() {
            return Some(entry);
        }
        match entry {
            AssistEntry::Group(group) => entries = group.children,
            AssistEntry::Action(_) => return None,
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_single_key_action() {
        let action = find_action("c");
        assert!(action.is_some());
        assert_eq!(action.unwrap().description, "Caffeine: Keep system awake");
    }

    #[test]
    fn test_find_grouped_action() {
        let action = find_action("vn");
        assert!(action.is_some());
        assert_eq!(action.unwrap().description, "Next Track: Go to next track");

        let action = find_action("vp");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Previous Track: Go to previous track"
        );
    }

    #[test]
    fn test_find_nonexistent_action() {
        assert!(find_action("z").is_none());
        assert!(find_action("vz").is_none());
        assert!(find_action("").is_none());
    }

    #[test]
    fn test_group_key_not_an_action() {
        assert!(find_action("v").is_none());
    }

    #[test]
    fn test_find_screenshot_action() {
        let action = find_action("sa");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Screenshot & Annotate: Take screenshot with flameshot"
        );
    }

    #[test]
    fn test_screenshot_group_key_not_an_action() {
        assert!(find_action("s").is_none());
    }

    #[test]
    fn test_find_screenshot_to_clipboard_action() {
        let action = find_action("sc");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Screenshot to Clipboard: Capture area to clipboard"
        );
    }

    #[test]
    fn test_find_fullscreen_screenshot_action() {
        let action = find_action("sf");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Fullscreen to Pictures: Fullscreen screenshot to Pictures folder"
        );
    }

    #[test]
    fn test_find_emoji_picker_action() {
        let action = find_action("e");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Emoji Picker: Open emoji picker"
        );
    }

    #[test]
    fn test_find_color_picker_action() {
        let action = find_action("k");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Color Picker: Pick color from screen"
        );
    }

    #[test]
    fn test_find_qr_encode_action() {
        let action = find_action("q");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "QR Encode Clipboard: Generate QR code from clipboard"
        );
    }

    #[test]
    fn test_find_help_action() {
        let action = find_action("h");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Help: Show all available assists"
        );
    }

    #[test]
    fn test_find_screenshot_ocr_action() {
        let action = find_action("sr");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "OCR Text Recognition: Extract text from selected area"
        );
    }

    #[test]
    fn test_find_qr_scan_action() {
        let action = find_action("sq");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "QR Code Scanner: Scan QR code from selected area"
        );
    }
    #[test]
    fn test_find_media_control_action() {
        let action = find_action("vc");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Control Media: Select player to play/pause"
        );
    }

    #[test]
    fn test_find_screen_record_area_action() {
        let action = find_action("sv");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Record Area (MP4): Screen record selected area (toggle)"
        );
    }

    #[test]
    fn test_find_screen_record_webm_action() {
        let action = find_action("sw");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Record Area (WebM): Smaller file, good browser support"
        );
    }

    #[test]
    fn test_find_screen_record_fullscreen_action() {
        let action = find_action("sg");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Record Fullscreen: Record entire screen (toggle)"
        );
    }

    #[test]
    fn test_find_kooha_action() {
        let action = find_action("sk");
        assert!(action.is_some());
        assert_eq!(action.unwrap().description, "Kooha: Open screen recorder");
    }

    #[test]
    fn test_find_screen_record_stop_action() {
        let action = find_action("sx");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Stop Recording: Stop current screen recording"
        );
    }

    #[test]
    fn test_find_screenshot_freeze_action() {
        let action = find_action("sz");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Freeze Area: Pin a screenshot of the selected area in place"
        );
    }

    #[test]
    fn test_find_settings_action() {
        let action = find_action("o");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Settings: Open instantOS settings manager"
        );
    }

    #[test]
    fn test_find_docs_action() {
        let action = find_action("id");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Documentation: Open instantOS documentation"
        );
    }

    #[test]
    fn test_find_keyhelp_action() {
        let action = find_action("ik");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Keyhelp: Explore and search instantWM keybinds"
        );
    }

    #[test]
    fn test_wallpaper_group_is_not_an_action() {
        assert!(find_action("w").is_none());
        assert_eq!(
            find_group_entries("w").map(|entries| entries.len()),
            Some(4)
        );
    }

    #[test]
    fn test_find_wallpaper_random_action() {
        let action = find_action("ww");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Random Wallpaper: Fetch a random wallpaper (wallhaven, picsum, bing, loremflickr)"
        );
    }

    #[test]
    fn test_find_wallpaper_colored_action() {
        let action = find_action("wc");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Colored Wallpaper: Solid-color wallpaper with the instantOS logo"
        );
    }

    #[test]
    fn test_find_wallpaper_set_from_file_action() {
        let action = find_action("ws");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Set from File: Pick a custom image as your wallpaper"
        );
    }

    #[test]
    fn test_find_wallpaper_repair_action() {
        let action = find_action("wr");
        assert!(action.is_some());
        assert_eq!(
            action.unwrap().description,
            "Repair Wallpaper: Re-apply or regenerate a broken wallpaper"
        );
    }

    #[test]
    fn test_contextual_help_chord_resolution() {
        assert_eq!(contextual_help_path("sh"), Some("s"));
        assert_eq!(contextual_help_path("ih"), Some("i"));
        assert_eq!(contextual_help_path("h"), None);
        assert_eq!(contextual_help_path("s"), None);
        assert_eq!(contextual_help_path("not-a-grouph"), None);
    }

    #[test]
    fn keys_are_unique_per_level_and_groups_reserve_h_for_help() {
        fn check_level(entries: &[AssistEntry], path: &str) {
            let scope = if path.is_empty() { "root" } else { path };
            let mut seen = std::collections::HashSet::new();
            for entry in entries {
                let key = entry.key();
                assert!(seen.insert(key), "duplicate key '{key}' in '{scope}'");
                if !path.is_empty() {
                    assert_ne!(
                        key, 'h',
                        "'h' in group '{path}' collides with the contextual help chord"
                    );
                }
                if let AssistEntry::Group(group) = entry {
                    check_level(group.children, &format!("{path}{}", group.key));
                }
            }
        }

        check_level(ASSISTS, "");
    }
}
