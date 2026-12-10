use anyhow::Result;
use clap::ValueEnum;
use std::path::{Path, PathBuf};

use crate::common::TildePath;
use crate::menu_utils::{
    ChecklistResult, ConfirmResult, FzfWrapper, Header, HeaderBuilder, PathInputSelection,
};
use crate::ui::catppuccin::{colors, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

use crate::video::cli::{TranscribeBackend, VideoProcessArgs};
use crate::video::transcript_language::TranscriptLanguage;

use super::types::{
    ChoiceItem, EnhanceBackendChoice, OutputChoice, PromptOutcome, RenderOptions, RenderToggle,
    ToggleItem, TranscriptChoice,
};

pub fn select_transcript_choice() -> Result<Option<TranscriptChoice>> {
    let items = vec![
        ChoiceItem::new(
            "auto",
            format!(
                "{} Use cached or auto transcription",
                format_icon_colored(NerdFont::Refresh, colors::TEAL)
            ),
            TranscriptChoice::Auto,
            PreviewBuilder::new()
                .header(NerdFont::Refresh, "Auto transcript")
                .text("Use the default backend’s cached transcript or generate one.")
                .build(),
        ),
        ChoiceItem::new(
            "provide",
            format!(
                "{} Provide transcript file",
                format_icon_colored(NerdFont::FileText, colors::PEACH)
            ),
            TranscriptChoice::Provide,
            PreviewBuilder::new()
                .header(NerdFont::FileText, "Provide transcript")
                .text("Select a timestamped transcript in WhisperX-compatible JSON.")
                .build(),
        ),
    ];

    select_choice("Transcript", "Select", items)
}

pub fn select_output_choice(title: &str, default_name: &str) -> Result<Option<OutputChoice>> {
    let items = vec![
        ChoiceItem::new(
            "default",
            format!(
                "{} Use default output",
                format_icon_colored(NerdFont::Check, colors::GREEN)
            ),
            OutputChoice::Default,
            PreviewBuilder::new()
                .header(NerdFont::Check, "Default output")
                .text(&format!("Default file name: {default_name}"))
                .build(),
        ),
        ChoiceItem::new(
            "custom",
            format!(
                "{} Choose output path",
                format_icon_colored(NerdFont::FolderOpen, colors::SAPPHIRE)
            ),
            OutputChoice::Custom,
            PreviewBuilder::new()
                .header(NerdFont::FolderOpen, "Custom output")
                .text("Pick or enter a custom output path.")
                .build(),
        ),
    ];

    select_choice(title, "Select", items)
}

pub fn resolve_output_path_from_selection(
    selection: PathInputSelection,
    default_name: &str,
) -> Result<Option<PathBuf>> {
    match selection {
        PathInputSelection::Manual(input) => {
            let trimmed = input.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let tilde_path = TildePath::from_str(trimmed);
            let mut path = tilde_path.into_path_buf();
            let treat_as_dir = trimmed.ends_with('/')
                || trimmed.ends_with(std::path::MAIN_SEPARATOR)
                || path.is_dir();
            if treat_as_dir {
                path = path.join(default_name);
            }
            Ok(Some(path))
        }
        PathInputSelection::Picker(path) | PathInputSelection::WinePrefix(path) => {
            let resolved = if path.is_dir() {
                path.join(default_name)
            } else {
                path
            };
            Ok(Some(resolved))
        }
        PathInputSelection::Cancelled => Ok(None),
    }
}

pub fn select_transcript_language() -> Result<Option<TranscriptLanguage>> {
    let items = vec![
        ChoiceItem::new(
            "en",
            format!(
                "{} English",
                format_icon_colored(NerdFont::Language, colors::GREEN)
            ),
            TranscriptLanguage::En,
            PreviewBuilder::new()
                .header(NerdFont::Language, "English")
                .text("Transcribe English speech.")
                .blank()
                .text("Default spoken language.")
                .build(),
        ),
        ChoiceItem::new(
            "de",
            format!(
                "{} German (Deutsch)",
                format_icon_colored(NerdFont::Language, colors::SAPPHIRE)
            ),
            TranscriptLanguage::De,
            PreviewBuilder::new()
                .header(NerdFont::Language, "German")
                .text("Transcribe German speech.")
                .build(),
        ),
    ];

    select_choice("Spoken language", "Select", items)
}

pub fn select_transcription_backend() -> Result<Option<TranscribeBackend>> {
    let items = TranscribeBackend::value_variants()
        .iter()
        .copied()
        .filter_map(|backend| {
            let (name, icon, color, description) = match backend {
                TranscribeBackend::Auto => return None,
                TranscribeBackend::Cohere => (
                    "Cohere Transcribe 2",
                    NerdFont::Check,
                    colors::GREEN,
                    "Use the default local model with word timestamps.",
                ),
                TranscribeBackend::Granite => (
                    "Granite Speech 4.1",
                    NerdFont::Keyboard,
                    colors::TEAL,
                    "Use Granite Speech locally with word timestamps.",
                ),
                TranscribeBackend::Whisperx => (
                    "WhisperX",
                    NerdFont::Sliders,
                    colors::SAPPHIRE,
                    "Use Whisper with word alignment and choose compute type, device, model, and VAD settings.",
                ),
            };
            let key = backend.to_possible_value()?.get_name().to_owned();
            Some(ChoiceItem::new(
                key,
                format!("{} {name}", format_icon_colored(icon, color)),
                backend,
                PreviewBuilder::new().header(icon, name).text(description).build(),
            ))
        })
        .collect();

    select_choice("Transcription backend", "Select", items)
}

pub fn select_render_options(for_preview: bool) -> Result<Option<RenderOptions>> {
    let mut items = vec![
        ToggleItem::new(
            RenderToggle::Reels,
            format!(
                "{} Reels mode (9:16)",
                format_icon_colored(NerdFont::Video, colors::PEACH)
            ),
            false,
            PreviewBuilder::new()
                .header(NerdFont::Video, "Reels mode")
                .text("Render in 9:16 format for short-form platforms.")
                .build(),
        ),
        ToggleItem::new(
            RenderToggle::Subtitles,
            format!(
                "{} Burn subtitles",
                format_icon_colored(NerdFont::FileText, colors::SAPPHIRE)
            ),
            false,
            PreviewBuilder::new()
                .header(NerdFont::FileText, "Subtitles")
                .text("Burn subtitles into the output video with karaoke-style highlighting.")
                .blank()
                .text("Works in both normal and reels mode.")
                .build(),
        ),
        ToggleItem::new(
            RenderToggle::Precache,
            format!(
                "{} Pre-cache slides only",
                format_icon_colored(NerdFont::Refresh, colors::TEAL)
            ),
            false,
            PreviewBuilder::new()
                .header(NerdFont::Refresh, "Pre-cache slides")
                .text("Generate slide assets without rendering the final video.")
                .build(),
        ),
    ];
    if !for_preview {
        items.extend([
            ToggleItem::new(
                RenderToggle::DryRun,
                format!(
                    "{} Dry run (print ffmpeg)",
                    format_icon_colored(NerdFont::Terminal, colors::BLUE)
                ),
                false,
                PreviewBuilder::new()
                    .header(NerdFont::Terminal, "Dry run")
                    .text("Print the ffmpeg command without executing.")
                    .build(),
            ),
            ToggleItem::new(
                RenderToggle::Force,
                format!(
                    "{} Force overwrite",
                    format_icon_colored(NerdFont::Warning, colors::YELLOW)
                ),
                false,
                PreviewBuilder::new()
                    .header(NerdFont::Warning, "Force overwrite")
                    .text("Overwrite existing output files.")
                    .build(),
            ),
        ]);
    }

    let title = if for_preview {
        "Preview Options"
    } else {
        "Render Options"
    };

    let selection = FzfWrapper::builder()
        .prompt("Toggle")
        .header(
            HeaderBuilder::new(NerdFont::Sliders, title)
                .subtitle("Toggle with Enter, then choose Save")
                .build(),
        )
        .responsive_layout()
        .checklist("Save")
        .checklist_dialog(items)?;

    match selection {
        ChecklistResult::Confirmed(items) => {
            let has = |target| items.iter().any(|item| item.key == target);
            Ok(Some(RenderOptions {
                common: VideoProcessArgs {
                    reels: has(RenderToggle::Reels),
                    subtitles: has(RenderToggle::Subtitles),
                    precache_slides: has(RenderToggle::Precache),
                    verbose: false,
                },
                dry_run: has(RenderToggle::DryRun),
                force: has(RenderToggle::Force),
            }))
        }
        ChecklistResult::Cancelled | ChecklistResult::Action(_) => Ok(None),
    }
}

pub fn select_enhance_backend_choice() -> Result<Option<EnhanceBackendChoice>> {
    let config = crate::video::config::VideoConfig::load().ok();
    let has_api_key = config
        .as_ref()
        .and_then(|cfg| cfg.auphonic_api_key.as_ref())
        .is_some();
    let has_preset = config
        .as_ref()
        .and_then(|cfg| cfg.auphonic_preset_uuid.as_ref())
        .is_some();

    let auphonic_status = match (has_api_key, has_preset) {
        (true, true) => "Configured API key and preset",
        (true, false) => "API key set, preset missing",
        (false, _) => "No API key configured",
    };

    let items = vec![
        ChoiceItem::new(
            "clearvoice",
            format!(
                "{} ClearVoice enhancement (default)",
                format_icon_colored(NerdFont::Magic, colors::GREEN)
            ),
            EnhanceBackendChoice::ClearVoice,
            PreviewBuilder::new()
                .header(NerdFont::Magic, "ClearVoice enhancer")
                .text("Alibaba DAMO AI speech enhancement (denoise + restoration, 48 kHz fullband), then pure loudness (no compression). Default engine.")
                .build(),
        ),
        ChoiceItem::new(
            "local",
            format!(
                "{} Local enhancement",
                format_icon_colored(NerdFont::Cpu, colors::GREEN)
            ),
            EnhanceBackendChoice::Local,
            PreviewBuilder::new()
                .header(NerdFont::Cpu, "Local enhancer")
                .text("Denoise with DeepFilterNet and level with pure loudness (no compression).")
                .build(),
        ),
        ChoiceItem::new(
            "auphonic",
            format!(
                "{} Auphonic enhancer",
                format_icon_colored(NerdFont::CloudSync, colors::BLUE)
            ),
            EnhanceBackendChoice::Auphonic,
            PreviewBuilder::new()
                .header(NerdFont::CloudSync, "Auphonic enhancer")
                .text("Use Auphonic cloud processing.")
                .blank()
                .subtext(auphonic_status)
                .build(),
        ),
        ChoiceItem::new(
            "none",
            format!(
                "{} No enhancement",
                format_icon_colored(NerdFont::ArrowRight, colors::OVERLAY1)
            ),
            EnhanceBackendChoice::None,
            PreviewBuilder::new()
                .header(NerdFont::ArrowRight, "No enhancement")
                .text("Use the voice audio exactly as it is.")
                .build(),
        ),
    ];

    select_choice("Enhance", "Select", items)
}

pub fn select_choice<T: Clone>(
    title: &str,
    prompt: &str,
    items: Vec<ChoiceItem<T>>,
) -> Result<Option<T>> {
    let result = FzfWrapper::builder()
        .header(Header::fancy(title))
        .prompt(prompt)
        .responsive_layout()
        .items(items)
        .padded()
        .select_one()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(item) => Ok(Some(item.value)),
        crate::menu_utils::DialogOutcome::Cancelled => Ok(None),
    }
}

pub fn confirm_toggle(message: &str) -> Result<PromptOutcome<bool>> {
    match FzfWrapper::builder().confirm(message).confirm_dialog()? {
        ConfirmResult::Yes => Ok(PromptOutcome::Value(true)),
        ConfirmResult::No => Ok(PromptOutcome::Value(false)),
        ConfirmResult::Cancelled => Ok(PromptOutcome::Cancelled),
    }
}

pub fn confirm_action(message: &str, yes_text: &str, no_text: &str) -> Result<ConfirmResult> {
    FzfWrapper::builder()
        .confirm(message)
        .yes_text(yes_text)
        .no_text(no_text)
        .default_no()
        .confirm_dialog()
}

pub fn prompt_with_default(prompt: &str, default: &str) -> Result<PromptOutcome<String>> {
    let result = FzfWrapper::builder()
        .prompt(prompt)
        .query(default)
        .input()
        .ghost("Press Enter to keep default")
        .input_dialog()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Ok(PromptOutcome::Value(default.to_string()))
            } else {
                Ok(PromptOutcome::Value(trimmed.to_string()))
            }
        }
        crate::menu_utils::DialogOutcome::Cancelled => Ok(PromptOutcome::Cancelled),
    }
}

pub fn prompt_optional(prompt: &str, ghost: &str) -> Result<PromptOutcome<Option<String>>> {
    let result = FzfWrapper::builder()
        .prompt(prompt)
        .input()
        .ghost(ghost)
        .input_dialog()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Ok(PromptOutcome::Value(None))
            } else {
                Ok(PromptOutcome::Value(Some(trimmed.to_string())))
            }
        }
        crate::menu_utils::DialogOutcome::Cancelled => Ok(PromptOutcome::Cancelled),
    }
}

pub fn prompt_optional_path(prompt: &str, ghost: &str) -> Result<PromptOutcome<Option<PathBuf>>> {
    let result = FzfWrapper::builder()
        .prompt(prompt)
        .input()
        .ghost(ghost)
        .input_dialog()?;

    match result {
        crate::menu_utils::DialogOutcome::Submitted(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Ok(PromptOutcome::Value(None))
            } else {
                let path = TildePath::from_str(trimmed).into_path_buf();
                Ok(PromptOutcome::Value(Some(path)))
            }
        }
        crate::menu_utils::DialogOutcome::Cancelled => Ok(PromptOutcome::Cancelled),
    }
}

pub fn default_slide_output_name(markdown_path: &Path) -> String {
    let stem = markdown_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("slide");
    format!("{stem}.jpg")
}
