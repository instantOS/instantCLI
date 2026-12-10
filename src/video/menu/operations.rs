use anyhow::Result;

use crate::video::audio;
use crate::video::cli::{EnhanceArgs, SetupArgs, SlideArgs, TranscribeArgs, TranscribeBackend};
use crate::video::pipeline::{setup, transcribe};
use crate::video::slides;

use super::file_selection::{select_markdown_file, select_output_path};
use super::prompts::{
    confirm_toggle, default_slide_output_name, prompt_optional, prompt_with_default,
    select_enhance_backend_choice, select_output_choice, select_transcript_language,
    select_transcription_backend,
};
use super::types::{EnhanceBackendChoice, OutputChoice, PromptOutcome};

pub async fn run_transcribe() -> Result<()> {
    let suggestions = super::file_selection::discover_video_file_suggestions()?;
    let Some(video_path) = super::file_selection::select_video_file_with_suggestions(
        "Select video or audio for transcription",
        suggestions,
    )?
    else {
        return Ok(());
    };

    let language = match select_transcript_language()? {
        Some(lang) => lang,
        None => return Ok(()),
    };

    let backend = match select_transcription_backend()? {
        Some(backend) => backend,
        None => return Ok(()),
    };

    let mut args = TranscribeArgs::new(video_path, language);
    args.backend = backend;

    if backend == TranscribeBackend::Whisperx {
        args.compute_type = match prompt_with_default("Whisper compute type", &args.compute_type)? {
            PromptOutcome::Value(value) => value,
            PromptOutcome::Cancelled => return Ok(()),
        };

        args.device = match prompt_with_default("Target device", &args.device)? {
            PromptOutcome::Value(value) => value,
            PromptOutcome::Cancelled => return Ok(()),
        };

        args.vad_method = match prompt_with_default("VAD method", &args.vad_method)? {
            PromptOutcome::Value(value) => value,
            PromptOutcome::Cancelled => return Ok(()),
        };

        args.model = match prompt_optional("Whisper model (optional)", "Leave empty for default")? {
            PromptOutcome::Value(value) => value,
            PromptOutcome::Cancelled => return Ok(()),
        };
    }

    transcribe::handle_transcribe(args)
}

pub async fn run_slide() -> Result<()> {
    let suggestions = super::file_selection::discover_markdown_suggestions(None)?;
    let Some(markdown_path) = select_markdown_file("Select markdown for slide", suggestions)?
    else {
        return Ok(());
    };

    let reels = match confirm_toggle("Render in reels (9:16) format?")? {
        PromptOutcome::Value(value) => value,
        PromptOutcome::Cancelled => return Ok(()),
    };

    let default_output_name = default_slide_output_name(&markdown_path);
    let output_choice = match select_output_choice("Slide output", &default_output_name)? {
        Some(choice) => choice,
        None => return Ok(()),
    };

    let out_file = match output_choice {
        OutputChoice::Default => None,
        OutputChoice::Custom => {
            let start_dir = markdown_path.parent().map(|p| p.to_path_buf());
            match select_output_path(&default_output_name, start_dir)? {
                Some(path) => Some(path),
                None => return Ok(()),
            }
        }
    };

    slides::cli::handle_slide(SlideArgs {
        markdown: markdown_path,
        out_file,
        reels,
    })
}

pub async fn run_enhance() -> Result<()> {
    let suggestions = super::file_selection::discover_video_file_suggestions()?;
    let Some(input_path) = super::file_selection::select_video_file_with_suggestions(
        "Select audio or video to enhance",
        suggestions,
    )?
    else {
        return Ok(());
    };

    let backend_choice = match select_enhance_backend_choice()? {
        Some(choice) => choice,
        None => return Ok(()),
    };

    let backend = backend_choice.to_string();

    let (api_key, preset) = if matches!(backend_choice, EnhanceBackendChoice::Auphonic) {
        let api_key = match prompt_optional(
            "Auphonic API key (optional)",
            "Leave empty to use configured API key",
        )? {
            PromptOutcome::Value(value) => value,
            PromptOutcome::Cancelled => return Ok(()),
        };

        let preset = match prompt_optional(
            "Auphonic preset UUID (optional)",
            "Leave empty to use configured preset",
        )? {
            PromptOutcome::Value(value) => value,
            PromptOutcome::Cancelled => return Ok(()),
        };

        (api_key, preset)
    } else {
        (None, None)
    };

    let force = match confirm_toggle("Force reprocess even if cached?")? {
        PromptOutcome::Value(force) => force,
        PromptOutcome::Cancelled => return Ok(()),
    };

    audio::handle_enhance(EnhanceArgs {
        input_file: input_path,
        backend,
        force,
        preset,
        api_key,
    })
    .await
}

pub async fn run_setup() -> Result<()> {
    let force = match confirm_toggle("Force setup even if already configured?")? {
        PromptOutcome::Value(force) => force,
        PromptOutcome::Cancelled => return Ok(()),
    };

    setup::handle_setup(SetupArgs { force }).await
}
