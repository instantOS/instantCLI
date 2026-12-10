use clap::{Args, Subcommand, ValueEnum, ValueHint};
use std::path::PathBuf;

use crate::video::transcript_language::TranscriptLanguage;

#[derive(Subcommand, Debug, Clone)]
pub enum VideoCommands {
    /// Convert a timestamped transcript into editable video markdown
    Convert(ConvertArgs),
    /// Append another recording to a video markdown file
    Append(AppendArgs),
    /// Generate a timestamped transcript for a video
    Transcribe(TranscribeArgs),
    /// Render a video according to edits in a markdown file
    Render(RenderArgs),
    /// Preview the edited timeline with mpv
    Preview(PreviewArgs),
    /// Generate a slide image from a markdown file
    Slide(SlideArgs),
    /// Validate and show statistics for a video markdown file
    Check(CheckArgs),
    /// Enhance audio with the configured enhancer (clearvoice, local, auphonic)
    #[command(alias = "preprocess")]
    Enhance(EnhanceArgs),
    /// Setup video tools
    Setup(SetupArgs),
    /// Interactive video menu (guided workflows)
    Menu {
        /// Open the menu in a GUI terminal window
        #[arg(long = "gui")]
        gui: bool,
    },
}

#[derive(Args, Debug, Clone)]
pub struct SetupArgs {
    /// Force setup even if already configured
    #[arg(long)]
    pub force: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ConvertArgs {
    /// Source video file
    #[arg(value_hint = ValueHint::FilePath)]
    pub video: PathBuf,

    /// Timestamped transcript file (WhisperX-compatible JSON)
    #[arg(short = 't', long = "transcript", value_hint = ValueHint::FilePath)]
    pub transcript: Option<PathBuf>,

    /// Optional output file path; defaults to <videoname>.video.md next to the video
    #[arg(short = 'o', long = "out-file", value_hint = ValueHint::FilePath)]
    pub out_file: Option<PathBuf>,

    /// Overwrite existing markdown file
    #[arg(long)]
    pub force: bool,

    /// Transcription language (speech recognition and word alignment)
    #[arg(long, value_enum, default_value_t = TranscriptLanguage::En)]
    pub language: TranscriptLanguage,
}

#[derive(Args, Debug, Clone)]
pub struct AppendArgs {
    /// Existing markdown file to append to
    #[arg(value_hint = ValueHint::FilePath)]
    pub markdown: PathBuf,

    /// Source video file to append
    #[arg(value_hint = ValueHint::FilePath)]
    pub video: PathBuf,

    /// Timestamped transcript file (WhisperX-compatible JSON)
    #[arg(short = 't', long = "transcript", value_hint = ValueHint::FilePath)]
    pub transcript: Option<PathBuf>,

    /// Overwrite existing markdown file
    #[arg(long)]
    pub force: bool,

    /// Transcription language (speech recognition and word alignment)
    #[arg(long, value_enum, default_value_t = TranscriptLanguage::En)]
    pub language: TranscriptLanguage,
}

/// Transcription backend for `ins video transcribe`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum TranscribeBackend {
    /// Use Cohere Transcribe 2 by default
    #[default]
    Auto,
    /// Cohere Transcribe 2 (full 2B model, transcribe.cpp, Vulkan/CPU)
    Cohere,
    /// Granite Speech 4.1 (transcribe.cpp, Vulkan/CPU)
    Granite,
    /// WhisperX (faster-whisper and wav2vec2 forced alignment)
    Whisperx,
}

const DEFAULT_WHISPERX_COMPUTE_TYPE: &str = "int8";
const DEFAULT_WHISPERX_DEVICE: &str = "cpu";
const DEFAULT_WHISPERX_VAD_METHOD: &str = "silero";

#[derive(Args, Debug, Clone)]
pub struct TranscribeArgs {
    /// Source video or audio file to transcribe
    #[arg(value_hint = ValueHint::FilePath)]
    pub video: PathBuf,

    /// WhisperX compute type (e.g. int8, float16)
    #[arg(long, default_value = DEFAULT_WHISPERX_COMPUTE_TYPE)]
    pub compute_type: String,

    /// Target device for WhisperX (e.g. cpu, cuda)
    #[arg(long, default_value = DEFAULT_WHISPERX_DEVICE)]
    pub device: String,

    /// Optional Whisper model override for the WhisperX backend
    #[arg(long)]
    pub model: Option<String>,

    /// WhisperX voice activity detection method (e.g. silero, pyannote, audit)
    #[arg(long, default_value = DEFAULT_WHISPERX_VAD_METHOD)]
    pub vad_method: String,

    /// Re-generate transcript even if cached
    #[arg(long)]
    pub force: bool,

    /// Transcription backend (auto = Cohere Transcribe 2)
    #[arg(long, value_enum, default_value_t = TranscribeBackend::Auto)]
    pub backend: TranscribeBackend,

    /// Granite GGUF model path or download URL (selects Granite with --backend auto)
    #[arg(long)]
    pub granite_model: Option<String>,

    /// Spoken language for transcription and word alignment
    #[arg(long, value_enum, default_value_t = TranscriptLanguage::En)]
    pub language: TranscriptLanguage,
}

impl TranscribeArgs {
    pub(crate) fn new(video: PathBuf, language: TranscriptLanguage) -> Self {
        Self {
            video,
            compute_type: DEFAULT_WHISPERX_COMPUTE_TYPE.into(),
            device: DEFAULT_WHISPERX_DEVICE.into(),
            model: None,
            vad_method: DEFAULT_WHISPERX_VAD_METHOD.into(),
            force: false,
            backend: TranscribeBackend::default(),
            granite_model: None,
            language,
        }
    }
}

#[derive(Args, Debug, Clone)]
pub struct RenderArgs {
    /// Markdown file describing the edited timeline
    #[arg(value_hint = ValueHint::FilePath)]
    pub markdown: PathBuf,

    /// Optional output path; defaults to <videoname>_edit.<ext>
    #[arg(short = 'o', long = "out-file", value_hint = ValueHint::FilePath)]
    pub out_file: Option<PathBuf>,

    /// Overwrite an existing output file
    #[arg(long)]
    pub force: bool,

    /// Show the ffmpeg command that would be executed without running it
    #[arg(long)]
    pub dry_run: bool,

    #[command(flatten)]
    pub common: VideoProcessArgs,
}

#[derive(Args, Debug, Clone)]
pub struct PreviewArgs {
    /// Markdown file describing the edited timeline
    #[arg(value_hint = ValueHint::FilePath)]
    pub markdown: PathBuf,

    #[command(flatten)]
    pub common: VideoProcessArgs,

    /// Seek to specific time in seconds before starting preview
    #[arg(long, value_name = "SECONDS")]
    pub seek: Option<f64>,
}

/// Common arguments for video processing commands (render, preview)
#[derive(Args, Debug, Clone)]
pub struct VideoProcessArgs {
    /// Pre-cache slides without processing
    #[arg(long = "precache-slides")]
    pub precache_slides: bool,

    /// Process in Instagram Reels/TikTok format (9:16 vertical)
    #[arg(long)]
    pub reels: bool,

    /// Burn subtitles into the output (works in both normal and reels mode)
    #[arg(long)]
    pub subtitles: bool,

    /// Show raw output instead of progress bar
    #[arg(long)]
    pub verbose: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SlideArgs {
    /// Markdown file containing the slide text
    #[arg(value_hint = ValueHint::FilePath)]
    pub markdown: PathBuf,

    /// Optional output path; defaults to <markdownfilename>.jpg
    #[arg(short = 'o', long = "out-file", value_hint = ValueHint::FilePath)]
    pub out_file: Option<PathBuf>,

    /// Render in Instagram Reels/TikTok format (9:16 vertical)
    #[arg(long)]
    pub reels: bool,
}

#[derive(Args, Debug, Clone)]
pub struct CheckArgs {
    /// Markdown file describing the edited timeline
    #[arg(value_hint = ValueHint::FilePath)]
    pub markdown: PathBuf,
}

#[derive(Args, Debug, Clone)]
pub struct EnhanceArgs {
    /// Source video or audio file to enhance
    #[arg(value_hint = ValueHint::FilePath)]
    pub input_file: PathBuf,

    /// Enhancer backend: auto (configured enhancer), clearvoice, local, auphonic, none
    #[arg(long, default_value = "auto")]
    pub backend: String,

    /// Force reprocessing even if cached
    #[arg(long)]
    pub force: bool,

    /// Auphonic Preset UUID (only for auphonic backend)
    #[arg(long)]
    pub preset: Option<String>,

    /// Auphonic API key (only for auphonic backend)
    #[arg(long)]
    pub api_key: Option<String>,
}
