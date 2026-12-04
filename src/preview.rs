use anyhow::Result;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::env;

use crate::common::shell::{current_exe_command, shell_quote};
use crate::settings::defaultapps::{
    ARCHIVE_MIME_TYPES, AUDIO_MIME_TYPES, IMAGE_MIME_TYPES, VIDEO_MIME_TYPES,
};

const BROWSER_MIME_TYPES: &[&str] = &["text/html"];
const TEXT_EDITOR_MIME_TYPES: &[&str] = &["text/plain"];
const EMAIL_MIME_TYPES: &[&str] = &["x-scheme-handler/mailto"];
const FILE_MANAGER_MIME_TYPES: &[&str] = &["inode/directory"];
const PDF_VIEWER_MIME_TYPES: &[&str] = &["application/pdf"];
use crate::ui::prelude::NerdFont;
use crate::ui::preview::PreviewBuilder;

mod appearance;
mod bluetooth;
pub(crate) mod cache;
mod default_apps;
mod disks;
mod dot_repository;
mod file;
mod game_save;
mod game_sync;
mod helpers;
mod keyboard;
mod keyhelp;
mod mime;
mod mouse;
mod package;
mod timezone;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum PreviewId {
    #[value(name = "keyboard-layout")]
    KeyboardLayout,
    #[value(name = "tty-keymap")]
    TtyKeymap,
    #[value(name = "login-screen-layout")]
    LoginScreenLayout,
    #[value(name = "timezone")]
    Timezone,
    #[value(name = "mime-type")]
    MimeType,
    #[value(name = "bluetooth")]
    Bluetooth,
    #[value(name = "dark-mode")]
    DarkMode,
    #[value(name = "gtk-theme")]
    GtkTheme,
    #[value(name = "icon-theme")]
    IconTheme,
    #[value(name = "cursor-theme")]
    CursorTheme,
    #[value(name = "mouse-sensitivity")]
    MouseSensitivity,
    #[value(name = "default-image-viewer")]
    DefaultImageViewer,
    #[value(name = "default-video-player")]
    DefaultVideoPlayer,
    #[value(name = "default-audio-player")]
    DefaultAudioPlayer,
    #[value(name = "default-archive-manager")]
    DefaultArchiveManager,
    #[value(name = "default-browser")]
    DefaultBrowser,
    #[value(name = "default-text-editor")]
    DefaultTextEditor,
    #[value(name = "default-email")]
    DefaultEmail,
    #[value(name = "default-file-manager")]
    DefaultFileManager,
    #[value(name = "default-pdf-viewer")]
    DefaultPdfViewer,
    #[value(name = "disk")]
    Disk,
    #[value(name = "dot-repository")]
    DotRepository,
    #[value(name = "partition")]
    Partition,
    #[value(name = "file-suggestion")]
    FileSuggestion,
    #[value(name = "desktop-application")]
    DesktopApplication,
    #[value(name = "package")]
    Package,
    #[value(name = "installed-package")]
    InstalledPackage,
    #[value(name = "apt")]
    Apt,
    #[value(name = "dnf")]
    Dnf,
    #[value(name = "zypper")]
    Zypper,
    #[value(name = "pacman")]
    Pacman,
    #[value(name = "snap")]
    Snap,
    #[value(name = "pkg")]
    Pkg,
    #[value(name = "apk")]
    Apk,
    #[value(name = "flatpak")]
    Flatpak,
    #[value(name = "aur")]
    Aur,
    #[value(name = "cargo")]
    Cargo,
    #[value(name = "setting")]
    Setting,
    #[value(name = "systemd-service")]
    SystemdService,
    #[value(name = "game-save")]
    GameSave,
    #[value(name = "game-info")]
    GameInfo,
    #[value(name = "game-sync")]
    GameSync,
    /// Per-keybind rich preview for `ins keyhelp`.
    #[value(name = "keyhelp")]
    Keyhelp,
}

impl std::fmt::Display for PreviewId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let val = self.to_possible_value().expect("no skipped variants");
        f.write_str(val.get_name())
    }
}

pub fn preview_command(id: PreviewId) -> String {
    let exe = current_exe_command();
    format!("{exe} preview --id {id} --key \"$1\"")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DotRepositoryPreviewPayload {
    repo_name: String,
    repo_path: std::path::PathBuf,
    url: String,
    configured_branch: Option<String>,
    enabled: bool,
    read_only: bool,
}

impl DotRepositoryPreviewPayload {
    pub(crate) fn new(
        repo_name: impl Into<String>,
        repo_path: std::path::PathBuf,
        url: impl Into<String>,
        configured_branch: Option<String>,
        enabled: bool,
        read_only: bool,
    ) -> Self {
        Self {
            repo_name: repo_name.into(),
            repo_path,
            url: url.into(),
            configured_branch,
            enabled,
            read_only,
        }
    }

    pub(crate) fn to_key(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }
}

/// Preview command for a specific setting by ID.
pub fn preview_command_for_setting(setting_id: &str) -> String {
    let exe = current_exe_command();
    format!(
        "{exe} preview --id setting --key {}",
        shell_quote(setting_id)
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSavePreviewPayload {
    pub name: String,
    pub platform: String,
    pub platform_short: String,
    pub save_path: Option<String>,
    pub game_path: Option<String>,
    pub prefix_path: Option<String>,
    pub existing: bool,
    pub tracked_name: Option<String>,
}

impl GameSavePreviewPayload {
    pub fn preview_command(&self) -> String {
        let exe = current_exe_command();
        let key = serde_json::to_string(self).unwrap_or_default();
        format!("{exe} preview --id game-save --key {}", shell_quote(&key))
    }
}

pub fn handle_preview_command(
    id: PreviewId,
    key: Option<String>,
    mime_type: Option<String>,
) -> Result<()> {
    let ctx = PreviewContext {
        key,
        mime_type,
        columns: env_usize("FZF_PREVIEW_COLUMNS"),
        lines: env_usize("FZF_PREVIEW_LINES"),
    };

    if should_use_collect_preview_cache(id, &ctx) {
        let output = match cache::get_or_render(id, &ctx, || render_preview(id, &ctx)) {
            Ok(text) => text,
            Err(err) => render_error_preview(id, err),
        };
        print!("{output}");
        return Ok(());
    }

    // Package previews use streaming so the header appears immediately while
    // the (potentially slow) package manager command runs.
    if let Some(result) = try_render_streaming(id, &ctx) {
        return result;
    }

    let output = match render_preview(id, &ctx) {
        Ok(text) => text,
        Err(err) => render_error_preview(id, err),
    };

    print!("{output}");
    Ok(())
}

fn should_use_collect_preview_cache(id: PreviewId, ctx: &PreviewContext) -> bool {
    ctx.key().is_some()
        && !matches!(
            id,
            PreviewId::Package
                | PreviewId::InstalledPackage
                | PreviewId::Apt
                | PreviewId::Dnf
                | PreviewId::Zypper
                | PreviewId::Pacman
                | PreviewId::Snap
                | PreviewId::Apk
                | PreviewId::Pkg
                | PreviewId::Flatpak
                | PreviewId::Aur
                | PreviewId::Cargo
                | PreviewId::MimeType
                | PreviewId::DefaultImageViewer
                | PreviewId::DefaultVideoPlayer
                | PreviewId::DefaultAudioPlayer
                | PreviewId::DefaultArchiveManager
                | PreviewId::DefaultBrowser
                | PreviewId::DefaultTextEditor
                | PreviewId::DefaultEmail
                | PreviewId::DefaultFileManager
                | PreviewId::DefaultPdfViewer
                | PreviewId::GameSave
                | PreviewId::GameInfo
                | PreviewId::GameSync
        )
}

/// Static spec for the nine default-app previews.
/// Single source of truth shared by the streaming and collect paths so copy
/// changes only need to happen in one place.
struct DefaultAppSpec {
    title: &'static str,
    icon: NerdFont,
    summary: &'static str,
    mime_types: &'static [&'static str],
}

fn default_app_spec(id: PreviewId) -> Option<DefaultAppSpec> {
    match id {
        PreviewId::DefaultImageViewer => Some(DefaultAppSpec {
            title: "Image Viewer",
            icon: NerdFont::Image,
            summary: "Set your default image viewer for photos and pictures.",
            mime_types: IMAGE_MIME_TYPES,
        }),
        PreviewId::DefaultVideoPlayer => Some(DefaultAppSpec {
            title: "Video Player",
            icon: NerdFont::Video,
            summary: "Set your default video player for movies and videos.",
            mime_types: VIDEO_MIME_TYPES,
        }),
        PreviewId::DefaultAudioPlayer => Some(DefaultAppSpec {
            title: "Audio Player",
            icon: NerdFont::Music,
            summary: "Set your default audio player for music and podcasts.",
            mime_types: AUDIO_MIME_TYPES,
        }),
        PreviewId::DefaultArchiveManager => Some(DefaultAppSpec {
            title: "Archive Manager",
            icon: NerdFont::Archive,
            summary: "Set your default archive manager for ZIP, TAR, and other compressed files.",
            mime_types: ARCHIVE_MIME_TYPES,
        }),
        PreviewId::DefaultBrowser => Some(DefaultAppSpec {
            title: "Web Browser",
            icon: NerdFont::Globe,
            summary: "Set your default web browser for opening links and HTML files.",
            mime_types: BROWSER_MIME_TYPES,
        }),
        PreviewId::DefaultTextEditor => Some(DefaultAppSpec {
            title: "Text Editor",
            icon: NerdFont::FileText,
            summary: "Set your default text editor for opening text files.",
            mime_types: TEXT_EDITOR_MIME_TYPES,
        }),
        PreviewId::DefaultEmail => Some(DefaultAppSpec {
            title: "Email Client",
            icon: NerdFont::ExternalLink,
            summary: "Set your default email client for mailto: links.",
            mime_types: EMAIL_MIME_TYPES,
        }),
        PreviewId::DefaultFileManager => Some(DefaultAppSpec {
            title: "File Manager",
            icon: NerdFont::Folder,
            summary: "Set your default file manager for browsing folders.",
            mime_types: FILE_MANAGER_MIME_TYPES,
        }),
        PreviewId::DefaultPdfViewer => Some(DefaultAppSpec {
            title: "PDF Viewer",
            icon: NerdFont::FilePdf,
            summary: "Set your default PDF viewer for documents.",
            mime_types: PDF_VIEWER_MIME_TYPES,
        }),
        _ => None,
    }
}

/// Try to render a preview using the streaming path.
/// Returns `Some(result)` if this preview ID supports streaming, `None` otherwise.
fn try_render_streaming(id: PreviewId, ctx: &PreviewContext) -> Option<Result<()>> {
    use package::{
        render_apk_impl, render_apt_impl, render_aur_impl, render_cargo_impl, render_dnf_impl,
        render_flatpak_impl, render_manager_preview_streaming as mgr_stream, render_pacman_impl,
        render_pkg_impl, render_snap_impl, render_zypper_impl,
    };

    match id {
        // Package previews — shell out to package managers which can be slow
        PreviewId::Package => Some(package::render_package_preview_streaming(ctx)),
        PreviewId::InstalledPackage => {
            Some(package::render_installed_package_preview_streaming(ctx))
        }
        PreviewId::Apt => Some(mgr_stream(id, ctx, render_apt_impl)),
        PreviewId::Dnf => Some(mgr_stream(id, ctx, render_dnf_impl)),
        PreviewId::Zypper => Some(mgr_stream(id, ctx, render_zypper_impl)),
        PreviewId::Pacman => Some(mgr_stream(id, ctx, render_pacman_impl)),
        PreviewId::Snap => Some(mgr_stream(id, ctx, render_snap_impl)),
        PreviewId::Apk => Some(mgr_stream(id, ctx, render_apk_impl)),
        PreviewId::Pkg => Some(mgr_stream(id, ctx, render_pkg_impl)),
        PreviewId::Flatpak => Some(mgr_stream(id, ctx, render_flatpak_impl)),
        PreviewId::Aur => Some(mgr_stream(id, ctx, render_aur_impl)),
        PreviewId::Cargo => Some(mgr_stream(id, ctx, render_cargo_impl)),

        // MIME type preview — queries xdg-mime + scans desktop files
        PreviewId::MimeType => Some(mime::render_mime_type_preview_streaming(ctx)),

        // Default app previews — query xdg-mime per MIME type
        PreviewId::DefaultImageViewer
        | PreviewId::DefaultVideoPlayer
        | PreviewId::DefaultAudioPlayer
        | PreviewId::DefaultArchiveManager
        | PreviewId::DefaultBrowser
        | PreviewId::DefaultTextEditor
        | PreviewId::DefaultEmail
        | PreviewId::DefaultFileManager
        | PreviewId::DefaultPdfViewer => {
            let spec = default_app_spec(id).expect("default app spec must exist");
            Some(stream_default_app(
                id,
                ctx,
                spec.title,
                spec.icon,
                spec.summary,
                spec.mime_types,
            ))
        }
        PreviewId::GameSave => Some(game_save::render_game_save_preview_streaming(ctx)),
        PreviewId::GameSync => Some(game_sync::render_game_sync_preview_streaming(ctx)),

        _ => None,
    }
}

fn stream_default_app(
    id: PreviewId,
    ctx: &PreviewContext,
    title: &str,
    icon: NerdFont,
    summary: &str,
    mime_types: &[&str],
) -> Result<()> {
    cache::render_streaming_cached(id, ctx, |writer| {
        default_apps::render_default_app_impl(title, icon, summary, mime_types, writer)
    })
}

pub(crate) struct PreviewContext {
    key: Option<String>,
    mime_type: Option<String>,
    columns: Option<usize>,
    lines: Option<usize>,
}

impl PreviewContext {
    pub(crate) fn key(&self) -> Option<&str> {
        self.key.as_deref().filter(|k| !k.is_empty())
    }

    pub(crate) fn columns(&self) -> Option<usize> {
        self.columns
    }
}

fn render_preview(id: PreviewId, ctx: &PreviewContext) -> Result<String> {
    match id {
        PreviewId::KeyboardLayout => keyboard::render_keyboard_layout_preview(),
        PreviewId::TtyKeymap => keyboard::render_tty_keymap_preview(),
        PreviewId::LoginScreenLayout => keyboard::render_login_screen_layout_preview(),
        PreviewId::Timezone => timezone::render_timezone_preview(ctx),
        PreviewId::MimeType => mime::render_mime_type_preview(ctx),
        PreviewId::Bluetooth => bluetooth::render_bluetooth_preview(),
        PreviewId::DarkMode => appearance::render_dark_mode_preview(),
        PreviewId::GtkTheme => appearance::render_gtk_theme_preview(),
        PreviewId::IconTheme => appearance::render_icon_theme_preview(),
        PreviewId::CursorTheme => appearance::render_cursor_theme_preview(),
        PreviewId::MouseSensitivity => mouse::render_mouse_sensitivity_preview(),
        PreviewId::DefaultImageViewer
        | PreviewId::DefaultVideoPlayer
        | PreviewId::DefaultAudioPlayer
        | PreviewId::DefaultArchiveManager
        | PreviewId::DefaultBrowser
        | PreviewId::DefaultTextEditor
        | PreviewId::DefaultEmail
        | PreviewId::DefaultFileManager
        | PreviewId::DefaultPdfViewer => {
            let spec = default_app_spec(id).expect("default app spec must exist");
            default_apps::render_default_app_preview(
                spec.title,
                spec.icon,
                spec.summary,
                spec.mime_types,
            )
        }
        PreviewId::Disk => disks::render_disk_preview(ctx),
        PreviewId::DotRepository => dot_repository::render_dot_repository_preview(ctx),
        PreviewId::Partition => disks::render_partition_preview(ctx),
        PreviewId::FileSuggestion => file::render_file_suggestion_preview(ctx),
        PreviewId::DesktopApplication => match ctx.key() {
            Some(key) => crate::applications::app_info::render_application_preview(key),
            None => anyhow::bail!("Application preview requires a desktop entry"),
        },
        PreviewId::Setting => render_setting_preview(ctx),
        PreviewId::SystemdService => render_systemd_service_preview(ctx),
        PreviewId::GameSave => game_save::render_game_save_preview(ctx),
        PreviewId::GameInfo => Ok(match ctx.key() {
            Some(name) => crate::game::games::selection::render_game_preview(name),
            None => "No game selected".to_string(),
        }),
        PreviewId::Keyhelp => keyhelp::render_keyhelp_preview(ctx),
        // Package previews are always handled by try_render_streaming
        _ => unreachable!("preview {id} should be handled by streaming path"),
    }
}

fn render_error_preview(id: PreviewId, err: anyhow::Error) -> String {
    PreviewBuilder::new()
        .header(NerdFont::Warning, "Preview Unavailable")
        .subtext(&format!("Failed to render '{id}'"))
        .blank()
        .text(&err.to_string())
        .build_string()
}

fn render_setting_preview(ctx: &PreviewContext) -> Result<String> {
    use crate::settings::setting::{SettingState, setting_by_id};
    use crate::ui::catppuccin::colors;

    let setting_id = ctx
        .key()
        .ok_or_else(|| anyhow::anyhow!("No setting ID provided"))?;
    let setting = setting_by_id(setting_id)
        .ok_or_else(|| anyhow::anyhow!("Setting '{}' not found", setting_id))?;

    let meta = setting.metadata();
    let category = crate::settings::category_tree::get_category_for_setting(meta.id)
        .unwrap_or(crate::settings::setting::Category::System);
    let icon_color = meta.icon_color.unwrap_or_else(|| category.meta().color);

    let mut builder = PreviewBuilder::new()
        .line(icon_color, Some(meta.icon), meta.title)
        .separator()
        .blank();

    if let Some(cmd) = setting.preview_command() {
        let output = std::process::Command::new("bash")
            .arg("-c")
            .arg(&cmd)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_else(|_| format!("Failed to run preview command: {}", cmd));
        builder = builder.text(&output);
    } else {
        match crate::settings::store::SettingsStore::load() {
            Ok(store) => {
                let settings_ctx =
                    crate::settings::context::SettingsContext::new(store, false, false);
                let state = setting.get_display_state(&settings_ctx);

                match state {
                    SettingState::Toggle { enabled: true } => {
                        builder = builder
                            .line(colors::GREEN, Some(NerdFont::Check), "Enabled")
                            .blank();
                    }
                    SettingState::Toggle { enabled: false } => {
                        builder = builder
                            .line(colors::RED, Some(NerdFont::Cross), "Disabled")
                            .blank();
                    }
                    SettingState::Choice { current_label } => {
                        builder = builder.field("Current", &current_label).blank();
                    }
                    SettingState::Action | SettingState::Command => {}
                }
            }
            Err(_) => {
                builder = builder.subtext("(Could not load settings store)").blank();
            }
        }

        for line in meta.summary.lines() {
            builder = builder.text(line);
        }
    }

    Ok(builder.build_string())
}

fn render_systemd_service_preview(ctx: &PreviewContext) -> Result<String> {
    use crate::ui::catppuccin::colors;

    let key = ctx
        .key()
        .ok_or_else(|| anyhow::anyhow!("No service name provided"))?;

    let parts: Vec<&str> = key.splitn(2, ':').collect();
    let service_name = parts[0];
    let scope = parts.get(1).copied().unwrap_or("system");

    let scope_args: Vec<&str> = if scope == "user" {
        vec!["--user"]
    } else {
        vec![]
    };

    let properties = std::process::Command::new("systemctl")
        .args([
            "show",
            service_name,
            "--property=ActiveState,UnitFileState,Description",
        ])
        .args(&scope_args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| parse_systemd_preview_properties(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default();
    let active = properties.active.unwrap_or_else(|| "unknown".to_string());
    let enabled = properties.enabled.unwrap_or_else(|| "unknown".to_string());
    let description = properties.description.unwrap_or_default();

    let active_color = match active.as_str() {
        "active" => colors::GREEN,
        "failed" => colors::RED,
        "inactive" => colors::OVERLAY0,
        _ => colors::YELLOW,
    };

    let enabled_color = match enabled.as_str() {
        "enabled" => colors::GREEN,
        "disabled" => colors::OVERLAY0,
        "static" => colors::BLUE,
        "transient" => colors::MAUVE,
        "masked" => colors::RED,
        _ => colors::SUBTEXT0,
    };

    let enabled_display = match enabled.as_str() {
        "transient" => "Transient (no unit file)",
        s => s,
    };

    let scope_label = if scope == "user" { "User" } else { "System" };

    let mut builder = PreviewBuilder::new()
        .header(NerdFont::Server, service_name)
        .field("Description", &description)
        .blank()
        .line(
            active_color,
            Some(NerdFont::CheckCircle),
            &format!("Status: {}", active),
        )
        .line(
            enabled_color,
            Some(NerdFont::ToggleOn),
            &format!("Enabled: {}", enabled_display),
        )
        .field("Scope", scope_label)
        .blank()
        .separator()
        .blank();

    // Show recent logs inline — use remaining preview lines
    // Header + fields take ~10 lines, leave the rest for logs
    let log_lines = ctx.lines.unwrap_or(40).saturating_sub(12).max(5);
    let log_output = std::process::Command::new("journalctl")
        .args([
            "-u",
            service_name,
            "-n",
            &log_lines.to_string(),
            "--no-pager",
            "--output=short",
        ])
        .args(&scope_args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    if log_output.is_empty() {
        builder = builder.subtext("No logs available");
    } else {
        builder = builder.subtext("Recent logs:");
        builder = builder.blank();
        for line in log_output.lines() {
            builder = builder.raw(line);
        }
    }

    Ok(builder.build_string())
}

#[derive(Default)]
struct SystemdPreviewProperties {
    active: Option<String>,
    enabled: Option<String>,
    description: Option<String>,
}

fn parse_systemd_preview_properties(output: &str) -> SystemdPreviewProperties {
    let mut properties = SystemdPreviewProperties::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "ActiveState" => properties.active = Some(value.to_string()),
            "UnitFileState" => {
                properties.enabled = Some(if value.is_empty() {
                    "transient".to_string()
                } else {
                    value.to_string()
                });
            }
            "Description" => properties.description = Some(value.to_string()),
            _ => {}
        }
    }
    properties
}

fn env_usize(name: &str) -> Option<usize> {
    env::var(name).ok().and_then(|v| v.parse::<usize>().ok())
}

#[cfg(test)]
mod systemd_preview_tests {
    use super::*;

    #[test]
    fn parses_systemd_properties_from_one_query() {
        let properties = parse_systemd_preview_properties(
            "ActiveState=active\nUnitFileState=enabled\nDescription=Example Service\n",
        );
        assert_eq!(properties.active.as_deref(), Some("active"));
        assert_eq!(properties.enabled.as_deref(), Some("enabled"));
        assert_eq!(properties.description.as_deref(), Some("Example Service"));
    }

    #[test]
    fn empty_unit_file_state_means_transient() {
        let properties = parse_systemd_preview_properties("UnitFileState=\n");
        assert_eq!(properties.enabled.as_deref(), Some("transient"));
    }
}
