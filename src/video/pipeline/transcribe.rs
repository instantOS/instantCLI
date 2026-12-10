use anyhow::{Context, Result, bail};
use duct::cmd;
use indicatif::{ProgressBar, ProgressStyle};
use std::fs;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::ui::prelude::{Level, OutputFormat, emit, get_output_format};

use crate::video::cli::{TranscribeArgs, TranscribeBackend};
use crate::video::config::VideoDirectories;
use crate::video::support::WHISPERX_UVX_ARGS;
use crate::video::support::ffmpeg::{AudioExtractSpec, extract_audio};
use crate::video::support::transcript::parse_transcript_json;
use crate::video::support::utils::{canonicalize_existing, compute_file_hash};

const TRANSCRIBE_DRIVER: &str = include_str!("transcribe_driver.py");
const HF_CLI_VERSION: &str = "1.27.0";

pub(super) const TRANSCRIBE_DRIVER_PYTHON: &str = "3.12";
// Preserve the runtime used for Granite timestamps and Silero speech review.
pub(super) const GRANITE_TRANSCRIBE_CPP_PACKAGE: &str = "transcribe-cpp==0.4.1";

struct LocalModel {
    name: &'static str,
    repo: &'static str,
    filename: &'static str,
    revision: &'static str,
    package: &'static str,
}

const GRANITE: LocalModel = LocalModel {
    name: "Granite Speech",
    repo: "handy-computer/granite-speech-4.1-2b-plus-gguf",
    filename: "granite-speech-4.1-2b-plus-Q8_0.gguf",
    revision: "f73a59df77fef89ac0a34bc539d09d756793b065",
    package: GRANITE_TRANSCRIBE_CPP_PACKAGE,
};

const COHERE: LocalModel = LocalModel {
    name: "Cohere Transcribe 2",
    repo: "handy-computer/cohere-transcribe-2.0-gguf",
    filename: "cohere-transcribe-2.0-Q8_0.gguf",
    revision: "c5ee570b152bafdede71a08da15a10526d889209",
    package: "transcribe-cpp==0.6.0",
};

/// How many captured output lines to keep for error reporting.
const OUTPUT_TAIL_LINES: usize = 24;

pub fn handle_transcribe(mut args: TranscribeArgs) -> Result<()> {
    args.video = canonicalize_existing(&args.video)?;
    let video_hash = compute_file_hash(&args.video)?;
    let directories = VideoDirectories::new()?;
    transcribe_video(&directories, &video_hash, &args).map(|_| ())
}

pub(super) fn transcribe_video(
    directories: &VideoDirectories,
    video_hash: &str,
    args: &TranscribeArgs,
) -> Result<PathBuf> {
    let video_path = args.video.as_path();
    let cache_paths = directories.cache_paths(video_hash, args.language);
    cache_paths.ensure_directories()?;
    emit(
        Level::Info,
        "video.transcribe.start",
        &format!("Starting transcription for {}...", video_path.display()),
        None,
    );
    let backend = resolve_backend(args);
    let transcript_path = match backend {
        BackendChoice::Cohere => cache_paths.cohere_transcript_cache_path(),
        BackendChoice::Granite => cache_paths.transcript_cache_path().to_path_buf(),
        BackendChoice::WhisperX => cache_paths.whisperx_transcript_cache_path(),
    };
    if transcript_path.exists() && !args.force {
        emit(
            Level::Info,
            "video.transcribe.cached",
            &format!(
                "Transcript already cached at {} (use --force to regenerate)",
                transcript_path.display()
            ),
            None,
        );
        return Ok(transcript_path);
    }

    let work_dir = tempfile::tempdir_in(cache_paths.transcript_dir())
        .context("Failed to create transcription workspace")?;
    let models_dir = directories.models_dir();
    let output_path = match backend {
        BackendChoice::Cohere | BackendChoice::Granite => {
            let model = match backend {
                BackendChoice::Cohere => &COHERE,
                _ => &GRANITE,
            };
            let model_path = if backend == BackendChoice::Granite {
                ensure_granite_model(args, &models_dir)?
            } else {
                download_default_model(model, &models_dir)?
            };
            run_local_model(video_path, work_dir.path(), &model_path, model, args)?
        }
        BackendChoice::WhisperX => {
            emit(
                Level::Info,
                "video.transcribe.backend",
                "Using WhisperX",
                None,
            );
            run_whisperx(video_path, work_dir.path(), args)?;
            work_dir.path().join(
                video_path
                    .with_extension("json")
                    .file_name()
                    .context("Missing WhisperX transcript filename")?,
            )
        }
    };
    fs::rename(&output_path, &transcript_path).with_context(|| {
        format!(
            "Failed to publish transcript at {}",
            transcript_path.display()
        )
    })?;

    emit(
        Level::Success,
        "video.transcribe.success",
        &format!("Generated transcript at {}", transcript_path.display()),
        None,
    );

    Ok(transcript_path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackendChoice {
    Cohere,
    Granite,
    WhisperX,
}

fn resolve_backend(args: &TranscribeArgs) -> BackendChoice {
    match args.backend {
        TranscribeBackend::Auto if args.granite_model.is_some() => BackendChoice::Granite,
        TranscribeBackend::Auto | TranscribeBackend::Cohere => BackendChoice::Cohere,
        TranscribeBackend::Granite => BackendChoice::Granite,
        TranscribeBackend::Whisperx => BackendChoice::WhisperX,
    }
}

/// Resolve an explicit `--granite-model` local file or URL download target.
fn custom_granite_model_path(spec: &str, models_dir: &Path) -> Result<PathBuf> {
    let local = Path::new(spec);
    if local.is_file() {
        return Ok(local.to_path_buf());
    }
    if spec.starts_with("http://") || spec.starts_with("https://") {
        let name = spec
            .rsplit(['/', '?'])
            .find(|part| !part.is_empty())
            .unwrap_or(GRANITE.filename);
        return Ok(models_dir.join(name));
    }
    bail!("--granite-model must be an existing file or an http(s) URL (got {spec:?})");
}

/// Ensure the Granite GGUF exists, downloading it on demand.
///
/// The built-in model uses Hugging Face's content-addressed cache and returns
/// its snapshot path directly, avoiding a second 2.4 GB copy. Explicit HTTP
/// URLs use the generic downloader because they need not point at the Hub.
fn ensure_granite_model(args: &TranscribeArgs, models_dir: &Path) -> Result<PathBuf> {
    let Some(url) = args.granite_model.as_deref() else {
        return download_default_model(&GRANITE, models_dir);
    };
    let target = custom_granite_model_path(url, models_dir)?;
    if target.exists() {
        return Ok(target);
    }

    emit(
        Level::Info,
        "video.transcribe.model_download",
        &format!(
            "Downloading Granite model to {} (one-time, ~2.4 GB)...",
            target.display()
        ),
        None,
    );
    fs::create_dir_all(models_dir)
        .with_context(|| format!("Failed to create model directory {}", models_dir.display()))?;
    download_file(url, &target, "Granite model")?;
    Ok(target)
}

fn download_default_model(model: &LocalModel, models_dir: &Path) -> Result<PathBuf> {
    let cache_dir = models_dir.join("huggingface");
    fs::create_dir_all(&cache_dir).with_context(|| {
        format!(
            "Failed to create Hugging Face cache directory {}",
            cache_dir.display()
        )
    })?;

    emit(
        Level::Info,
        "video.transcribe.model_download",
        &format!(
            "Resolving {} model through Hugging Face (downloads once, ~2.4 GB; revision {})...",
            model.name, model.revision
        ),
        None,
    );

    let output = Command::new("uvx")
        .args(["--from", &format!("hf=={HF_CLI_VERSION}"), "hf", "download"])
        .arg(model.repo)
        .arg(model.filename)
        .args(["--revision", model.revision, "--cache-dir"])
        .arg(&cache_dir)
        .arg("--quiet")
        .output()
        .with_context(|| format!("Failed to run `uvx hf download` for {}", model.name))?;

    if !output.status.success() {
        bail!(
            "Hugging Face download of {} failed (exit {}):\n{}",
            model.name,
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let stdout = String::from_utf8(output.stdout)
        .context("`hf download --quiet` returned a non-UTF-8 model path")?;
    let downloaded = stdout
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .map(PathBuf::from)
        .context("`hf download --quiet` did not return the downloaded model path")?;
    if downloaded.file_name() != Some(std::ffi::OsStr::new(model.filename)) {
        bail!(
            "Hugging Face returned unexpected {} model path {}",
            model.name,
            downloaded.display()
        );
    }
    let downloaded = canonicalize_existing(&downloaded)
        .context("Hugging Face returned a model path that does not exist")?;
    let canonical_cache = fs::canonicalize(&cache_dir).with_context(|| {
        format!(
            "Failed to resolve Hugging Face cache directory {}",
            cache_dir.display()
        )
    })?;
    if !downloaded.starts_with(&canonical_cache) {
        bail!(
            "Hugging Face returned unexpected {} model path {}",
            model.name,
            downloaded.display()
        );
    }
    Ok(downloaded)
}

/// Stream `url` to `dest` atomically via a `.part` temp file, emitting
/// throttled progress events when the server provides Content-Length.
///
/// Runs on a dedicated thread: `reqwest::blocking` cannot be created or
/// dropped inside an async runtime (ins runs under tokio), but a fresh OS
/// thread has no runtime context, so the blocking client is safe there.
pub(super) fn download_file(url: &str, dest: &Path, what: &str) -> Result<()> {
    let url = url.to_string();
    let dest = dest.to_path_buf();
    let progress_what = what.to_string();
    let worker_what = what.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<u64>();

    let worker = thread::spawn(move || -> Result<(), String> {
        let client = reqwest::blocking::Client::builder()
            .user_agent("ins/0.1")
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))?;
        let mut response = client
            .get(&url)
            .send()
            .map_err(|e| format!("Failed to start download of {worker_what} from {url}: {e}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "Download of {worker_what} failed: HTTP {}",
                response.status()
            ));
        }

        let parent = dest
            .parent()
            .ok_or_else(|| format!("Model path {} has no parent directory", dest.display()))?;
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create model directory {}: {e}", parent.display()))?;

        let file_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "model".to_string());
        let tmp = parent.join(format!(".{file_name}.part"));
        let mut file = fs::File::create(&tmp).map_err(|e| {
            format!(
                "Failed to create temporary download file {}: {e}",
                tmp.display()
            )
        })?;

        let total = response.content_length().unwrap_or(0);
        let mut done: u64 = 0;
        let mut last_emitted: u64 = 0;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let n = response
                .read(&mut buffer)
                .map_err(|e| format!("Failed while downloading {worker_what}: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])
                .map_err(|e| format!("Failed while writing downloaded {worker_what}: {e}"))?;
            done += n as u64;
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            if pct >= last_emitted + 5 && tx.send(pct).is_err() {
                break; // caller went away
            }
            last_emitted = pct;
        }
        if total > 0 && done != total {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "Download of {worker_what} was truncated ({done} of {total} bytes)"
            ));
        }
        fs::rename(&tmp, &dest).map_err(|e| {
            format!(
                "Failed to move downloaded {worker_what} into place at {}: {e}",
                dest.display()
            )
        })?;
        Ok(())
    });

    for pct in rx {
        emit(
            Level::Info,
            "video.transcribe.model_download",
            &format!("Downloading {progress_what}... {pct}%"),
            None,
        );
    }
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("download worker thread panicked"))?
        .map_err(anyhow::Error::msg)
}

fn run_local_model(
    video: &Path,
    work_dir: &Path,
    model_path: &Path,
    model: &LocalModel,
    args: &TranscribeArgs,
) -> Result<PathBuf> {
    let driver_path = work_dir.join("transcribe_driver.py");
    fs::write(&driver_path, TRANSCRIBE_DRIVER)
        .with_context(|| format!("Failed to write driver script {}", driver_path.display()))?;

    let wav_path = work_dir.join("source.wav");
    extract_audio(video, &wav_path, &AudioExtractSpec::MONO_16K_WAV)?;
    emit(
        Level::Info,
        "video.transcribe.inference_start",
        &format!(
            "Audio prepared. Transcribing with {} (transcribe.cpp)...",
            model.name
        ),
        None,
    );

    let output_path = work_dir.join("transcript.json");
    run_transcribe_driver(
        &driver_path,
        model_path,
        &wav_path,
        &output_path,
        model,
        args,
    )?;

    let contents = fs::read_to_string(&output_path)
        .with_context(|| format!("Failed to read {} transcript", model.name))?;
    if parse_transcript_json(&contents)?.is_empty() {
        bail!("{} produced no transcript cues", model.name);
    }
    Ok(output_path)
}

fn run_transcribe_driver(
    driver: &Path,
    model_path: &Path,
    wav: &Path,
    out: &Path,
    model: &LocalModel,
    args: &TranscribeArgs,
) -> Result<()> {
    let mut command = Command::new("uv");
    command
        .args([
            "run",
            "--no-project",
            "--python",
            TRANSCRIBE_DRIVER_PYTHON,
            "--with",
            model.package,
            "--with",
            "numpy",
        ])
        .arg("python")
        .arg(driver)
        .arg("--model")
        .arg(model_path)
        .arg("--wav")
        .arg(wav)
        .arg("--out")
        .arg(out)
        .arg("--language")
        .arg(args.language.code())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command
        .spawn()
        .context("Failed to spawn `uv run` for transcription")?;
    let stdout = child
        .stdout
        .take()
        .context("Failed to capture driver stdout")?;
    let stderr = child
        .stderr
        .take()
        .context("Failed to capture driver stderr")?;

    let progress = Arc::new(Mutex::new(TranscriptionProgress::new()?));
    let stdout_reader = spawn_output_reader(stdout, Arc::clone(&progress));
    let stderr_reader = spawn_output_reader(stderr, Arc::clone(&progress));

    let started = Instant::now();
    let mut next_heartbeat = Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .context("Failed to poll transcription process")?
        {
            break status;
        }
        let elapsed = started.elapsed();
        if elapsed >= next_heartbeat {
            if let Ok(progress) = progress.lock() {
                progress.heartbeat(elapsed);
            }
            next_heartbeat += Duration::from_secs(30);
        }
        thread::sleep(Duration::from_millis(500));
    };
    let stdout_lines = stdout_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stdout reader thread panicked"))?;
    let stderr_lines = stderr_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stderr reader thread panicked"))?;

    if let Ok(progress) = progress.lock() {
        progress.clear();
    }
    if !status.success() {
        bail!(
            "{} transcription failed (exit {status}):\n{}",
            model.name,
            format_tail(&stderr_lines)
        );
    }
    let _ = stdout_lines;
    Ok(())
}

/// One shared display for both driver streams and the process heartbeat.
/// Machine output retains progress events; redirected text is less frequent.
struct TranscriptionProgress {
    bar: Option<ProgressBar>,
    bar_style: ProgressStyle,
    finalizing_style: ProgressStyle,
    last_percent: Option<u64>,
    last_logged_percent: Option<u64>,
}

impl TranscriptionProgress {
    fn new() -> Result<Self> {
        let bar_style = ProgressStyle::with_template(
            "{spinner} [{elapsed_precise}] [{wide_bar}] {percent:>3}% Transcribing",
        )?
        .progress_chars("█▉▊▋▌▍▎▏ ");
        let finalizing_style =
            ProgressStyle::with_template("{spinner} [{elapsed_precise}] Finalizing transcript…")?;
        let interactive = get_output_format() == OutputFormat::Text
            && std::io::stdout().is_terminal()
            && std::io::stderr().is_terminal()
            && std::env::var("TERM").is_ok_and(|term| term != "dumb");
        let bar = if interactive {
            let bar = ProgressBar::new_spinner();
            bar.set_style(ProgressStyle::with_template(
                "{spinner} [{elapsed_precise}] Preparing transcription…",
            )?);
            bar.enable_steady_tick(Duration::from_millis(100));
            Some(bar)
        } else {
            None
        };
        Ok(Self {
            bar,
            bar_style,
            finalizing_style,
            last_percent: None,
            last_logged_percent: None,
        })
    }

    fn update(&mut self, done: u64, total: u64) {
        if total == 0 {
            return;
        }
        let done = done.min(total);
        let percent = ((u128::from(done) * 100) / u128::from(total)) as u64;
        // Driver windows can repeat rounded percentages, including 100%.
        if self
            .last_percent
            .is_some_and(|previous| percent <= previous)
        {
            return;
        }
        let first = self.last_percent.is_none();
        self.last_percent = Some(percent);
        if let Some(bar) = &self.bar {
            if first {
                bar.set_style(self.bar_style.clone());
            }
            bar.set_length(total);
            bar.set_position(done);
            if done == total {
                bar.set_style(self.finalizing_style.clone());
            }
        } else if get_output_format() == OutputFormat::Json
            || self
                .last_logged_percent
                .is_none_or(|previous| percent >= previous + 5)
            || percent == 100
        {
            self.last_logged_percent = Some(percent);
            emit(
                Level::Info,
                "video.transcribe.progress",
                &format!("Transcribing... {percent}%"),
                Some(serde_json::json!({"done_ms": done, "total_ms": total, "percent": percent})),
            );
        }
    }

    fn heartbeat(&self, elapsed: Duration) {
        if self.bar.is_none() {
            emit(
                Level::Info,
                "video.transcribe.heartbeat",
                &format!("Still transcribing... {} elapsed", format_elapsed(elapsed)),
                None,
            );
        }
    }

    fn warning(&self, line: &str) {
        let show = || emit(Level::Warn, "video.transcribe.warning", line, None);
        if let Some(bar) = &self.bar {
            bar.suspend(show);
        } else {
            show();
        }
    }

    fn clear(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}

impl Drop for TranscriptionProgress {
    fn drop(&mut self) {
        self.clear();
    }
}

fn format_elapsed(elapsed: Duration) -> String {
    let total_seconds = elapsed.as_secs();
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    if minutes == 0 {
        format!("{seconds}s")
    } else {
        format!("{minutes}m {seconds:02}s")
    }
}

fn format_tail(lines: &[String]) -> String {
    lines.join("\n").trim().to_string()
}

/// Drain one output stream: translate `TC_PROGRESS <done> <total>` lines into
/// progress events and keep a rolling tail of everything else for errors.
fn spawn_output_reader(
    stream: impl Read + Send + 'static,
    progress: Arc<Mutex<TranscriptionProgress>>,
) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        let reader = BufReader::new(stream);
        let mut tail: Vec<String> = Vec::new();
        for line in reader.lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            if let Some(rest) = line.strip_prefix("TC_PROGRESS ") {
                if let Some((done, total)) = rest.split_once(' ')
                    && let (Ok(done), Ok(total)) = (done.parse::<u64>(), total.parse::<u64>())
                    && let Ok(mut progress) = progress.lock()
                {
                    progress.update(done, total);
                }
                continue;
            }
            if is_diagnostic_warning(&line)
                && let Ok(progress) = progress.lock()
            {
                progress.warning(&line);
            }
            if tail.len() >= OUTPUT_TAIL_LINES {
                tail.remove(0);
            }
            tail.push(line);
        }
        tail
    })
}

fn is_diagnostic_warning(line: &str) -> bool {
    let lowercase = line.to_ascii_lowercase();
    lowercase.contains("warning")
        || lowercase.contains("warn:")
        || lowercase.starts_with("tcwarn ")
        || lowercase.starts_with("error:")
}

fn run_whisperx(video: &Path, output_dir: &Path, args: &TranscribeArgs) -> Result<()> {
    let video = video.to_string_lossy();
    let output_dir = output_dir.to_string_lossy();

    let language = args.language.code();
    let align_model = args.language.align_model();

    let mut whisper_args: Vec<&str> = vec![
        "whisperx",
        &video,
        "--language",
        language,
        "--output_format",
        "json",
        "--output_dir",
        &output_dir,
        "--vad_method",
        &args.vad_method,
        "--compute_type",
        &args.compute_type,
        "--device",
        &args.device,
        "--align_model",
        align_model,
        "--batch_size",
        "4",
        "--segment_resolution",
        "sentence",
        "--beam_size",
        "5",
        "--patience",
        "1.0",
        "--max_line_width",
        "42",
        "--threads",
        "8",
    ];

    if let Some(model) = &args.model {
        whisper_args.push("--model");
        whisper_args.push(model);
    }

    // Combine uvx base args with whisperx-specific args
    let mut full_args: Vec<&str> = WHISPERX_UVX_ARGS.to_vec();
    full_args.extend(whisper_args);

    cmd("uvx", &full_args)
        .run()
        .with_context(|| format!("Failed to run WhisperX for {}", video))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_with(backend: TranscribeBackend) -> TranscribeArgs {
        let mut args = TranscribeArgs::new(PathBuf::from("x.mp4"), Default::default());
        args.backend = backend;
        args
    }

    #[test]
    fn resolve_backend_auto_uses_cohere() {
        let mut args = args_with(TranscribeBackend::Auto);
        assert_eq!(resolve_backend(&args), BackendChoice::Cohere);
        args.granite_model = Some("custom.gguf".into());
        assert_eq!(resolve_backend(&args), BackendChoice::Granite);
    }

    #[test]
    fn resolve_backend_explicit_wins() {
        assert_eq!(
            resolve_backend(&args_with(TranscribeBackend::Granite)),
            BackendChoice::Granite
        );
        assert_eq!(
            resolve_backend(&args_with(TranscribeBackend::Whisperx)),
            BackendChoice::WhisperX
        );
    }

    #[test]
    fn custom_granite_model_path_accepts_local_file() {
        let dir = tempfile::tempdir().unwrap();
        let gguf = dir.path().join("custom.gguf");
        fs::write(&gguf, b"x").unwrap();
        let p = custom_granite_model_path(&gguf.to_string_lossy(), dir.path()).unwrap();
        assert_eq!(p, gguf);
    }

    #[test]
    fn custom_granite_model_path_rejects_invalid_spec() {
        let dir = tempfile::tempdir().unwrap();
        assert!(custom_granite_model_path("not-a-file", dir.path()).is_err());
    }

    #[test]
    fn elapsed_time_is_human_readable() {
        assert_eq!(format_elapsed(Duration::from_secs(30)), "30s");
        assert_eq!(format_elapsed(Duration::from_secs(125)), "2m 05s");
    }

    #[test]
    fn granite_progress_handles_duplicate_invalid_and_large_values() -> Result<()> {
        let mut progress = TranscriptionProgress::new()?;
        // A hidden bar exercises terminal updates without printing or changing
        // the global renderer used by other tests.
        progress.clear();
        let bar = ProgressBar::hidden();
        progress.bar = Some(bar.clone());

        progress.update(0, 0);
        assert_eq!(progress.last_percent, None);
        progress.update(270, 1000);
        assert_eq!(progress.last_percent, Some(27));
        assert_eq!(bar.position(), 270);
        progress.update(270, 1000);
        progress.update(100, 1000);
        assert_eq!(progress.last_percent, Some(27));
        assert_eq!(bar.position(), 270);
        progress.update(u64::MAX, u64::MAX);
        assert_eq!(progress.last_percent, Some(100));
        assert_eq!(bar.position(), u64::MAX);
        assert_eq!(bar.length(), Some(u64::MAX));
        progress.clear();
        assert!(bar.is_finished());
        Ok(())
    }

    #[test]
    fn granite_output_reader_updates_progress_and_retains_error_tail() -> Result<()> {
        let mut display = TranscriptionProgress::new()?;
        display.clear();
        let bar = ProgressBar::hidden();
        display.bar = Some(bar.clone());
        let progress = Arc::new(Mutex::new(display));
        let mut output = String::from("TC_PROGRESS bad data\nTC_PROGRESS 1 0\n");
        for i in 0..30 {
            output.push_str(&format!("backend diagnostic {i}\n"));
        }
        output.push_str("TC_PROGRESS 50 100\nTC_PROGRESS 50 100\nTC_PROGRESS 100 100\n");
        let tail = spawn_output_reader(std::io::Cursor::new(output), progress)
            .join()
            .map_err(|_| anyhow::anyhow!("output reader panicked"))?;
        assert_eq!(tail.len(), OUTPUT_TAIL_LINES);
        assert_eq!(
            tail.first().map(String::as_str),
            Some("backend diagnostic 6")
        );
        assert_eq!(
            tail.last().map(String::as_str),
            Some("backend diagnostic 29")
        );
        assert_eq!(bar.position(), 100);
        assert!(bar.is_finished());
        Ok(())
    }

    #[test]
    fn diagnostic_lines_are_distinguished_from_backend_chatter() {
        assert!(is_diagnostic_warning("WARNING: fallback in use"));
        assert!(is_diagnostic_warning("TCWARN timestamp alignment fallback"));
        assert!(is_diagnostic_warning("backend warn: slow path"));
        assert!(is_diagnostic_warning("error: recoverable decode issue"));
        assert!(!is_diagnostic_warning(
            "ggml_vulkan: Found 1 Vulkan devices"
        ));
    }

    #[test]
    fn local_driver_output_parses_as_transcript() {
        // The exact shape the embedded driver emits must feed parse_transcript_json.
        let json = r#"{
            "segments": [
                {
                    "start": 0.0, "end": 1.1,
                    "text": "Hallo Welt",
                    "words": [
                        {"word": "Hallo", "start": 0.0, "end": 0.4},
                        {"word": "Welt", "start": 0.5, "end": 1.1}
                    ]
                }
            ]
        }"#;
        let cues = parse_transcript_json(json).expect("driver JSON must parse");
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].words.len(), 2);
        assert_eq!(cues[0].text, "Hallo Welt");
    }
}
