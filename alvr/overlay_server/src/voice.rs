//! Opt-in local speech-to-text (STT) model manager, microphone capture (`cpal`), and inference
//! runner supporting `whisper.cpp` (Whisper Small / Large-v3-Turbo / Kotoba-Whisper) and
//! Fermion Research `Phonon-2` / `Phonon-2.5`.
//!
//! Strictly opt-in: nothing is ever downloaded or executed unless the user explicitly enables
//! voice input and downloads a model.

use alvr_common::{
    anyhow::{Context, Result, bail},
    parking_lot::Mutex,
};
use alvr_overlay_protocol::{
    OverlayHostConfig, VoiceLanguage, VoiceModelEngine, VoiceModelId, VoiceStatus,
};
use cpal::{
    Sample, SampleFormat,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const WHISPER_WIN_X64_ZIP_NAME: &str = "whisper-bin-x64.zip";
// The `releases/latest` entry of whisper.cpp is a source-only tag (`v1.x.y`) without binary assets,
// so `releases/latest/download/...` returns 404. Prebuilt binaries are attached to `bNNNN` tags.
// Used only if the GitHub API lookup fails.
const WHISPER_WIN_X64_ZIP_FALLBACK_URL: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";
const WHISPER_RELEASES_API_URL: &str =
    "https://api.github.com/repos/ggml-org/whisper.cpp/releases?per_page=30";

/// Finds the newest whisper.cpp release that actually ships the prebuilt Windows x64 archive.
fn resolve_whisper_win_x64_zip_url() -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent
        .get(WHISPER_RELEASES_API_URL)
        .header("User-Agent", "ALVR-Overlay-STT")
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("failed to query whisper.cpp releases")?;
    let releases: serde_json::Value = response
        .body_mut()
        .read_json()
        .context("failed to parse whisper.cpp releases")?;

    releases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .flat_map(|r| r["assets"].as_array().into_iter().flatten())
        .find(|a| a["name"].as_str() == Some(WHISPER_WIN_X64_ZIP_NAME))
        .and_then(|a| a["browser_download_url"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            alvr_common::anyhow::anyhow!("no release with {WHISPER_WIN_X64_ZIP_NAME} found")
        })
}

pub fn models_root(config_dir: &Path) -> PathBuf {
    config_dir.join("overlay_models")
}

fn whisper_bin_dir(config_dir: &Path) -> PathBuf {
    models_root(config_dir).join("bin").join("whisper")
}

pub fn whisper_cli_path(config_dir: &Path) -> PathBuf {
    let exe = if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    };
    whisper_bin_dir(config_dir).join(exe)
}

fn whisper_model_path(config_dir: &Path, model: VoiceModelId) -> PathBuf {
    models_root(config_dir).join("whisper").join(model.slug())
}

fn whisper_model_url(model: VoiceModelId) -> Option<&'static str> {
    match model {
        VoiceModelId::WhisperSmallQ5 => Some(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        ),
        VoiceModelId::WhisperLargeV3TurboQ5 => Some(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        ),
        VoiceModelId::KotobaWhisperV2 => Some(
            "https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml/resolve/main/ggml-kotoba-whisper-v2.0.bin",
        ),
        VoiceModelId::Phonon2En | VoiceModelId::Phonon25Multi => None,
    }
}

fn phonon_root(config_dir: &Path) -> PathBuf {
    models_root(config_dir).join("phonon")
}

fn phonon_venv_dir(config_dir: &Path) -> PathBuf {
    phonon_root(config_dir).join("venv")
}

fn phonon_hf_cache_dir(config_dir: &Path) -> PathBuf {
    phonon_root(config_dir).join("hf_cache")
}

fn phonon_cli_path(config_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        phonon_venv_dir(config_dir).join("Scripts").join("fermion.exe")
    } else {
        phonon_venv_dir(config_dir).join("bin").join("fermion")
    }
}

fn phonon_model_marker(config_dir: &Path, model: VoiceModelId) -> PathBuf {
    phonon_root(config_dir).join(format!(".installed-{}", model.slug()))
}

/// Checks locally whether a model (and its runtime) is downloaded and ready. Never touches network.
pub fn is_model_installed(config_dir: &Path, model: VoiceModelId) -> bool {
    match model.engine() {
        VoiceModelEngine::WhisperCpp => {
            whisper_cli_path(config_dir).is_file() && whisper_model_path(config_dir, model).is_file()
        }
        VoiceModelEngine::Phonon => {
            phonon_cli_path(config_dir).is_file() && phonon_model_marker(config_dir, model).is_file()
        }
    }
}

/// Computes the ready/idle status from local disk state only (zero network, zero downloads).
pub fn idle_status_for_config(config_dir: &Path, cfg: &OverlayHostConfig) -> VoiceStatus {
    if !cfg.voice_enabled {
        return VoiceStatus::Disabled;
    }
    match cfg.voice_model {
        Some(model) if is_model_installed(config_dir, model) => VoiceStatus::Idle { model },
        _ => VoiceStatus::NeedsModel,
    }
}

/// Removes a previously downloaded model from disk.
pub fn delete_model(config_dir: &Path, model: VoiceModelId) -> Result<()> {
    match model.engine() {
        VoiceModelEngine::WhisperCpp => {
            let p = whisper_model_path(config_dir, model);
            if p.exists() {
                fs::remove_file(&p)?;
            }
        }
        VoiceModelEngine::Phonon => {
            let marker = phonon_model_marker(config_dir, model);
            if marker.exists() {
                fs::remove_file(&marker)?;
            }
            let any_phonon_left = [VoiceModelId::Phonon2En, VoiceModelId::Phonon25Multi]
                .into_iter()
                .any(|m| phonon_model_marker(config_dir, m).is_file());
            if !any_phonon_left && phonon_hf_cache_dir(config_dir).exists() {
                let _ = fs::remove_dir_all(phonon_hf_cache_dir(config_dir));
            }
        }
    }
    Ok(())
}

fn configure_cmd(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

fn stream_download_file(
    url: &str,
    dest: &Path,
    on_progress: &dyn Fn(f32, &str),
    stage_label: &str,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dest.with_extension("part");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        // Models can be >1 GB; do not cap total time, only stalls.
        .timeout_global(None)
        .timeout_connect(Some(std::time::Duration::from_secs(30)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(120)))
        .build()
        .into();

    on_progress(0.0, stage_label);
    let response = agent
        .get(url)
        .header("User-Agent", "ALVR-Overlay-STT")
        .call()
        .with_context(|| format!("HTTP GET failed for {url}"))?;

    let total_len: Option<u64> = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok());

    let mut reader = response.into_body().into_reader();
    let mut file = File::create(&tmp)?;
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        downloaded += n as u64;
        let frac = total_len.map_or(-1.0, |tot| {
            if tot == 0 {
                -1.0
            } else {
                (downloaded as f32 / tot as f32).clamp(0.0, 1.0)
            }
        });
        on_progress(frac, stage_label);
    }
    file.flush()?;
    drop(file);

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp, dest)?;
    on_progress(1.0, stage_label);
    Ok(())
}

fn ensure_whisper_runtime(config_dir: &Path, on_progress: &dyn Fn(f32, &str)) -> Result<()> {
    if whisper_cli_path(config_dir).is_file() {
        return Ok(());
    }
    if !cfg!(windows) {
        bail!("Automatic whisper.cpp binary download is currently supported on Windows x64 only");
    }

    let bin_dir = whisper_bin_dir(config_dir);
    fs::create_dir_all(&bin_dir)?;
    let zip_path = bin_dir.join("whisper-bin-x64.zip");
    let zip_url = resolve_whisper_win_x64_zip_url().unwrap_or_else(|e| {
        alvr_common::warn!("{e:#}; falling back to pinned whisper.cpp runtime");
        WHISPER_WIN_X64_ZIP_FALLBACK_URL.to_owned()
    });
    stream_download_file(
        &zip_url,
        &zip_path,
        on_progress,
        "Downloading whisper.cpp runtime...",
    )?;

    on_progress(-1.0, "Extracting whisper.cpp runtime...");
    let file = File::open(&zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let Some(fname) = Path::new(entry.name()).file_name() else {
            continue;
        };
        let fname_str = fname.to_string_lossy();
        if fname_str.ends_with(".exe") || fname_str.ends_with(".dll") {
            let out_path = bin_dir.join(fname);
            let mut out_file = File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_file)?;
        }
    }
    let _ = fs::remove_file(&zip_path);

    if !whisper_cli_path(config_dir).is_file() {
        bail!(
            "whisper-cli.exe was not found in downloaded archive at {}",
            bin_dir.display()
        );
    }
    Ok(())
}

fn find_python_exe() -> Result<String> {
    for candidate in ["python", "py"] {
        let mut cmd = Command::new(candidate);
        if candidate == "py" {
            cmd.arg("-3");
        }
        cmd.arg("--version");
        configure_cmd(&mut cmd);
        if let Ok(out) = cmd.output()
            && out.status.success()
        {
            return Ok(candidate.to_owned());
        }
    }
    bail!(
        "Python 3.10+ is required for Phonon-2 / Phonon-2.5. Install Python from python.org or select a Whisper model instead."
    )
}

fn ensure_phonon_installed(
    config_dir: &Path,
    model: VoiceModelId,
    on_progress: &dyn Fn(f32, &str),
) -> Result<()> {
    let venv = phonon_venv_dir(config_dir);
    let cache_dir = phonon_hf_cache_dir(config_dir);
    fs::create_dir_all(&cache_dir)?;

    if !phonon_cli_path(config_dir).is_file() {
        let python = find_python_exe()?;
        on_progress(0.15, "Creating isolated Python venv for Phonon...");
        let mut venv_cmd = Command::new(&python);
        if python == "py" {
            venv_cmd.arg("-3");
        }
        venv_cmd.args(["-m", "venv"]).arg(&venv);
        configure_cmd(&mut venv_cmd);
        let status = venv_cmd.status().context("failed to create Python venv")?;
        if !status.success() {
            bail!("Failed to create Python venv for Phonon");
        }

        on_progress(0.40, "Installing fermion-research package...");
        let pip_exe = if cfg!(windows) {
            venv.join("Scripts").join("pip.exe")
        } else {
            venv.join("bin").join("pip")
        };
        let mut pip_cmd = Command::new(&pip_exe);
        pip_cmd.args(["install", "--upgrade", "fermion-research"]);
        configure_cmd(&mut pip_cmd);
        let out = pip_cmd.output().context("failed to run pip install")?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("pip install fermion-research failed: {}", err.trim());
        }
    }

    // Trigger model weight download & cache into isolated HF_HOME via a short silent WAV
    on_progress(0.75, "Downloading Phonon model weights...");
    let probe_wav = phonon_root(config_dir).join("_probe_silence.wav");
    write_wav_16k_mono(&probe_wav, &vec![0.0f32; 16_000])?;

    let mut run_cmd = Command::new(phonon_cli_path(config_dir));
    run_cmd
        .args(["transcribe", model.slug()])
        .arg(&probe_wav)
        .env("HF_HOME", &cache_dir);
    configure_cmd(&mut run_cmd);
    let out = run_cmd
        .output()
        .context("failed to invoke fermion CLI for initial weight download")?;
    let _ = fs::remove_file(&probe_wav);

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("Phonon weight download failed: {}", err.trim());
    }

    fs::write(phonon_model_marker(config_dir, model), model.slug())?;
    on_progress(1.0, "Ready");
    Ok(())
}

/// Explicitly downloads the chosen model (and its runtime if missing). Must ONLY be called after
/// explicit user action.
pub fn download_model(
    config_dir: &Path,
    model: VoiceModelId,
    on_progress: impl Fn(f32, &str),
) -> Result<()> {
    match model.engine() {
        VoiceModelEngine::WhisperCpp => {
            ensure_whisper_runtime(config_dir, &on_progress)?;
            let url = whisper_model_url(model)
                .ok_or_else(|| alvr_common::anyhow::anyhow!("Missing URL for {model:?}"))?;
            let dest = whisper_model_path(config_dir, model);
            stream_download_file(
                url,
                &dest,
                &on_progress,
                &format!("Downloading {}...", model.display_name()),
            )?;
            Ok(())
        }
        VoiceModelEngine::Phonon => ensure_phonon_installed(config_dir, model, &on_progress),
    }
}

/// Lists available OS microphone input devices (includes Quest virtual mic when ALVR mic is active).
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };
    devices
        .filter_map(|d| d.name().ok())
        .filter(|n| !n.is_empty())
        .collect()
}

/// Active microphone recorder capturing PCM audio via `cpal` into memory.
pub struct MicRecorder {
    _stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
}

// `cpal::Stream` is owned exclusively inside the voice recorder lifecycle on Windows WASAPI.
unsafe impl Send for MicRecorder {}

impl MicRecorder {
    pub fn start(preferred_device: Option<&str>) -> Result<Self> {
        let host = cpal::default_host();
        let device = if let Some(target) = preferred_device {
            host.input_devices()?
                .find(|d| d.name().ok().as_deref() == Some(target))
                .or_else(|| host.default_input_device())
        } else {
            host.default_input_device()
        }
        .ok_or_else(|| alvr_common::anyhow::anyhow!("No microphone input device found"))?;

        let supported = device
            .default_input_config()
            .context("failed to query default microphone format")?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let config: cpal::StreamConfig = supported.clone().into();
        let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(sample_rate as usize * 10)));
        let buf_cb = Arc::clone(&samples);

        let err_fn = |err| {
            alvr_common::error!("Voice recorder stream error: {err}");
        };

        let stream = match supported.sample_format() {
            SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _| push_mono(&buf_cb, data, channels),
                err_fn,
                None,
            )?,
            SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    let converted: Vec<f32> = data.iter().map(|s| s.to_sample::<f32>()).collect();
                    push_mono(&buf_cb, &converted, channels);
                },
                err_fn,
                None,
            )?,
            SampleFormat::U16 => device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    let converted: Vec<f32> = data.iter().map(|s| s.to_sample::<f32>()).collect();
                    push_mono(&buf_cb, &converted, channels);
                },
                err_fn,
                None,
            )?,
            other => bail!("Unsupported microphone sample format: {other:?}"),
        };

        stream.play().context("failed to start microphone capture")?;
        Ok(Self {
            _stream: stream,
            samples,
            sample_rate,
        })
    }

    /// Stops recording, resamples to 16 kHz mono 16-bit PCM WAV, and returns duration in seconds.
    pub fn stop_and_write_wav(self, wav_path: &Path) -> Result<f32> {
        drop(self._stream);
        let raw = self.samples.lock().clone();
        let duration_secs = raw.len() as f32 / self.sample_rate.max(1) as f32;
        let resampled = resample_linear(&raw, self.sample_rate, 16_000);
        write_wav_16k_mono(wav_path, &resampled)?;
        Ok(duration_secs)
    }
}

fn push_mono(dst: &Arc<Mutex<Vec<f32>>>, interleaved: &[f32], channels: usize) {
    let mut lock = dst.lock();
    // Cap at 60 seconds to prevent unbounded memory growth if left open accidentally.
    if lock.len() >= 48_000 * 60 {
        return;
    }
    if channels <= 1 {
        lock.extend_from_slice(interleaved);
    } else {
        let inv = 1.0 / channels as f32;
        for frame in interleaved.chunks_exact(channels) {
            let sum: f32 = frame.iter().copied().sum();
            lock.push(sum * inv);
        }
    }
}

pub fn resample_linear(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if input.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return input.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((input.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = i as f64 * ratio;
        let idx = (src_pos.floor() as usize).min(input.len() - 1);
        let next = (idx + 1).min(input.len() - 1);
        let frac = (src_pos - idx as f64) as f32;
        out.push(input[idx] * (1.0 - frac) + input[next] * frac);
    }
    out
}

pub fn write_wav_16k_mono(path: &Path, samples: &[f32]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let num_samples = samples.len() as u32;
    let data_bytes = num_samples * 2;
    let riff_size = 36 + data_bytes;

    let mut f = File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_size.to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    f.write_all(&1u16.to_le_bytes())?; // PCM format
    f.write_all(&1u16.to_le_bytes())?; // mono
    f.write_all(&16_000u32.to_le_bytes())?; // 16 kHz
    f.write_all(&(16_000u32 * 2).to_le_bytes())?; // byte rate
    f.write_all(&2u16.to_le_bytes())?; // block align
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;

    let mut pcm = Vec::with_capacity(data_bytes as usize);
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    f.write_all(&pcm)?;
    f.flush()?;
    Ok(())
}

/// Runs local STT inference on a 16 kHz mono WAV file using the chosen downloaded model.
pub fn transcribe_wav(
    config_dir: &Path,
    model: VoiceModelId,
    lang: VoiceLanguage,
    wav_path: &Path,
) -> Result<String> {
    if !is_model_installed(config_dir, model) {
        bail!("Model {} is not downloaded yet", model.display_name());
    }

    match model.engine() {
        VoiceModelEngine::WhisperCpp => {
            let mut cmd = Command::new(whisper_cli_path(config_dir));
            cmd.arg("-m")
                .arg(whisper_model_path(config_dir, model))
                .arg("-l")
                .arg(lang.whisper_code())
                .args(["-nt", "--no-prints"])
                .arg("-f")
                .arg(wav_path);
            configure_cmd(&mut cmd);
            let out = cmd.output().context("failed to execute whisper-cli")?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                bail!("whisper-cli failed: {}", err.trim());
            }
            let text = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Ok(text)
        }
        VoiceModelEngine::Phonon => {
            let mut cmd = Command::new(phonon_cli_path(config_dir));
            cmd.args(["transcribe", model.slug()])
                .arg(wav_path)
                .env("HF_HOME", phonon_hf_cache_dir(config_dir));
            configure_cmd(&mut cmd);
            let out = cmd.output().context("failed to execute fermion CLI")?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                bail!("fermion transcribe failed: {}", err.trim());
            }
            let text = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Ok(text)
        }
    }
}

/// Stateful voice dictation controller owned by `OverlayServerRuntime`.
pub struct VoiceSessionController {
    recorder: Option<MicRecorder>,
    transcribing: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for VoiceSessionController {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceSessionController {
    pub fn new() -> Self {
        Self {
            recorder: None,
            transcribing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub fn stop_recording(&mut self) {
        self.recorder = None;
    }

    pub fn on_config_updated(&mut self, cfg: &OverlayHostConfig) {
        if !cfg.voice_enabled {
            self.stop_recording();
        }
    }

    pub fn is_busy(&self) -> bool {
        self.recorder.is_some()
            || self
                .transcribing
                .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn current_status(&self, config_dir: &Path, cfg: &OverlayHostConfig) -> VoiceStatus {
        if self.recorder.is_some() {
            VoiceStatus::Listening
        } else if self
            .transcribing
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            VoiceStatus::Transcribing
        } else {
            idle_status_for_config(config_dir, cfg)
        }
    }

    /// Toggles dictation: Start listening -> Stop & transcribe asynchronously -> deliver text.
    pub fn toggle(
        &mut self,
        config_dir: PathBuf,
        cfg: &OverlayHostConfig,
        on_status: Arc<dyn Fn(VoiceStatus) + Send + Sync>,
        on_text: Arc<dyn Fn(String) + Send + Sync>,
    ) {
        if !cfg.voice_enabled {
            on_status(VoiceStatus::Disabled);
            return;
        }
        let Some(model) = cfg.voice_model else {
            on_status(VoiceStatus::NeedsModel);
            return;
        };
        if !is_model_installed(&config_dir, model) {
            on_status(VoiceStatus::NeedsModel);
            return;
        }
        if self
            .transcribing
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }

        if let Some(recorder) = self.recorder.take() {
            let wav_path = std::env::temp_dir().join(format!(
                "alvr_overlay_voice_{}.wav",
                std::process::id()
            ));
            match recorder.stop_and_write_wav(&wav_path) {
                Ok(secs) if secs < 0.15 => {
                    let _ = fs::remove_file(&wav_path);
                    on_status(VoiceStatus::Idle { model });
                }
                Ok(_) => {
                    self.transcribing
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    on_status(VoiceStatus::Transcribing);
                    let flag = Arc::clone(&self.transcribing);
                    let lang = cfg.voice_language;
                    let on_status_err = Arc::clone(&on_status);
                    let wav_cleanup = wav_path.clone();
                    let spawn_res = thread::Builder::new()
                        .name("alvr-overlay-voice-stt".into())
                        .spawn(move || {
                            let res = transcribe_wav(&config_dir, model, lang, &wav_path);
                            let _ = fs::remove_file(&wav_path);
                            flag.store(false, std::sync::atomic::Ordering::Relaxed);
                            match res {
                                Ok(text) => {
                                    if !text.is_empty() {
                                        on_text(text);
                                    }
                                    on_status(VoiceStatus::Idle { model });
                                }
                                Err(e) => {
                                    on_status(VoiceStatus::Error(format!("{e:#}")));
                                }
                            }
                        });
                    if let Err(e) = spawn_res {
                        self.transcribing
                            .store(false, std::sync::atomic::Ordering::Relaxed);
                        let _ = fs::remove_file(&wav_cleanup);
                        on_status_err(VoiceStatus::Error(format!(
                            "Failed to spawn voice transcription thread: {e}"
                        )));
                    }
                }
                Err(e) => {
                    on_status(VoiceStatus::Error(format!("Audio capture failed: {e:#}")));
                }
            }
        } else {
            match MicRecorder::start(cfg.voice_mic_device.as_deref()) {
                Ok(rec) => {
                    self.recorder = Some(rec);
                    on_status(VoiceStatus::Listening);
                }
                Err(e) => {
                    on_status(VoiceStatus::Error(format!("Mic open failed: {e:#}")));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in_voice_defaults_disabled_and_never_reports_installed_on_empty_dir() {
        let dir = std::env::temp_dir().join(format!(
            "alvr_overlay_voice_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let cfg = OverlayHostConfig::default();
        assert_eq!(idle_status_for_config(&dir, &cfg), VoiceStatus::Disabled);
        for &m in VoiceModelId::ALL {
            assert!(!is_model_installed(&dir, m));
        }

        let mut enabled_cfg = cfg;
        enabled_cfg.voice_enabled = true;
        assert_eq!(
            idle_status_for_config(&dir, &enabled_cfg),
            VoiceStatus::NeedsModel
        );
    }

    #[test]
    fn linear_resampler_and_wav_writer_produce_valid_16k_header() {
        let samples_48k: Vec<f32> = (0..480).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let resampled = resample_linear(&samples_48k, 48_000, 16_000);
        assert_eq!(resampled.len(), 160);

        let wav = std::env::temp_dir().join(format!(
            "alvr_overlay_wav_test_{}.wav",
            std::process::id()
        ));
        write_wav_16k_mono(&wav, &resampled).unwrap();
        let bytes = fs::read(&wav).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(bytes.len(), 44 + 160 * 2);
        let _ = fs::remove_file(&wav);
    }
}
