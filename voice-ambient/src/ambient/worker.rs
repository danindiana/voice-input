use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use voice_ambient::audio::{
    append_downmixed_i16, find_pipewire_device, quiet_stderr, resolve_input_config, rms_i16,
};
use voice_ambient::text::{self, format_timestamp_hms, sanitize_single_line};
use voice_ambient::whisper_infer;

use crate::ambient::app::{StatusLevel, Update};
use crate::ambient::db;

const CHUNK_SECS: usize = 5;
const MAX_BUFFER_SECS: usize = 15;
const LEVEL_INTERVAL: Duration = Duration::from_millis(100);

pub(crate) struct WhisperWorkerConfig {
    pub(crate) model_name: String,
    pub(crate) model_path: Option<PathBuf>,
    pub(crate) language: String,
    pub(crate) sample_rate: u32,
    pub(crate) db_path: Option<String>,
    pub(crate) save_transcript: bool,
}

/// Atomically creates a unique, owner-only (`0o600`, `O_NOFOLLOW`, `O_EXCL`)
/// transcript file under `~/.local/share/voice-input/transcripts/` (`0o700`),
/// preventing TOCTOU collisions between concurrent `voice-ambient` sessions.
fn create_unique_transcript_file() -> Result<(File, String), String> {
    let home = text::home_dir().ok_or_else(|| "HOME is not set".to_string())?;
    let dir = home.join(".local/share/voice-input/transcripts");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("failed to create transcript dir: {e}"))?;

    let ts = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let pid = std::process::id();

    for attempt in 0u32..100 {
        let candidate = if attempt == 0 {
            dir.join(format!("{ts}.txt"))
        } else {
            dir.join(format!("{ts}-{pid}-{attempt}.txt"))
        };
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&candidate)
        {
            Ok(f) => return Ok((f, candidate.to_string_lossy().into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("transcript file open failed: {e}")),
        }
    }
    Err("could not allocate unique transcript filename".to_string())
}

pub(crate) struct WorkerSignals {
    pub(crate) running: Arc<AtomicBool>,
    pub(crate) paused: Arc<AtomicBool>,
    pub(crate) model_ready: Arc<AtomicBool>,
    pub(crate) busy_skipped: Arc<AtomicBool>,
}

pub(crate) fn spawn_whisper(
    cfg: WhisperWorkerConfig,
    chunk_rx: Receiver<Vec<i16>>,
    tx: Sender<Update>,
    signals: WorkerSignals,
) -> thread::JoinHandle<()> {
    let WhisperWorkerConfig {
        model_name,
        model_path,
        language,
        sample_rate,
        db_path,
        save_transcript,
    } = cfg;
    let WorkerSignals {
        running,
        paused,
        model_ready,
        busy_skipped,
    } = signals;

    thread::spawn(move || {
        let load_label = match &model_path {
            Some(p) => p.display().to_string(),
            None => model_name.clone(),
        };
        let _ = tx.send(Update::Status(
            StatusLevel::Ok,
            format!("Loading whisper model: {load_label}"),
        ));

        let tx_status = tx.clone();
        let mut report = |msg: &str| {
            let _ = tx_status.send(Update::Status(StatusLevel::Ok, msg.to_string()));
        };
        let loaded_res = match &model_path {
            Some(p) => match p.to_str() {
                Some(s) => whisper_infer::try_load_model_quiet(s, &mut report),
                None => Err("model path is not valid UTF-8".to_string()),
            },
            None => whisper_infer::try_load_model_with_fallback_quiet(&model_name, &mut report),
        };

        let loaded = match loaded_res {
            Ok(m) => m,
            Err(e) => {
                let _ = tx.send(Update::FatalError(format!("Model error: {e}")));
                for _ in chunk_rx {}
                let _ = tx.send(Update::Quit);
                return;
            }
        };

        let _ = tx.send(Update::LoadedInfo {
            backend: loaded.backend,
            model: loaded.model_label,
            sample_rate,
            language: language.clone(),
        });

        // Bail out immediately if the user quit while the model was loading —
        // avoids creating empty DB sessions or 0-byte transcript files.
        if !running.load(Ordering::Acquire) {
            let _ = tx.send(Update::Quit);
            return;
        }

        let mut state = match quiet_stderr(|| loaded.ctx.create_state()) {
            Ok(s) => s,
            Err(e) => {
                let _ = tx.send(Update::FatalError(format!("Whisper state error: {e}")));
                for _ in chunk_rx {}
                let _ = tx.send(Update::Quit);
                return;
            }
        };

        let mut persistent_status: Option<(StatusLevel, String)> = None;

        let db_session: Option<(rusqlite::Connection, i64)> = match db_path.as_deref() {
            Some(p) => match db::open_db(p) {
                Ok(c) => match db::start_session(&c, &db::now_iso()) {
                    Ok(sid) => Some((c, sid)),
                    Err(e) => {
                        let _ = tx.send(Update::DbDisabled);
                        persistent_status = Some((
                            StatusLevel::Err,
                            format!("Recording (DB session err: {e})"),
                        ));
                        None
                    }
                },
                Err(e) => {
                    let _ = tx.send(Update::DbDisabled);
                    persistent_status =
                        Some((StatusLevel::Err, format!("Recording (DB error: {e})")));
                    None
                }
            },
            None => None,
        };

        let mut transcript_file: Option<File> = if save_transcript {
            match create_unique_transcript_file() {
                Ok((f, path)) => {
                    let _ = tx.send(Update::SavePath(Some(path)));
                    Some(f)
                }
                Err(e) => {
                    let _ = tx.send(Update::SavePath(None));
                    persistent_status =
                        Some((StatusLevel::Warn, format!("Recording ({e})")));
                    None
                }
            }
        } else {
            let _ = tx.send(Update::SavePath(None));
            None
        };

        match &persistent_status {
            Some((lvl, msg)) => {
                let _ = tx.send(Update::Status(*lvl, msg.clone()));
            }
            None => {
                let _ = tx.send(Update::Status(StatusLevel::Ok, "Recording".to_string()));
            }
        }

        // Signal audio worker that Whisper is initialized and ready to accept chunks.
        model_ready.store(true, Ordering::Release);

        for chunk in chunk_rx {
            if paused.load(Ordering::Acquire) {
                continue;
            }
            let cleared_busy = busy_skipped.swap(false, Ordering::AcqRel);
            if cleared_busy {
                match &persistent_status {
                    Some((lvl, msg)) => {
                        let _ = tx.send(Update::Status(*lvl, msg.clone()));
                    }
                    None => {
                        let _ = tx.send(Update::Status(StatusLevel::Ok, "Recording".to_string()));
                    }
                }
            }

            match whisper_infer::transcribe_with_state(
                &mut state,
                &chunk,
                sample_rate,
                Some(&language),
                true,
            ) {
                Ok(Some(raw_text)) => {
                    let ts = db::now_iso();
                    let clean_line = sanitize_single_line(&raw_text);
                    if clean_line.trim().is_empty() {
                        continue;
                    }
                    if let Some((ref c, sid)) = db_session {
                        if let Err(e) = db::record_utterance(c, sid, &ts, &clean_line) {
                            let msg = format!("Recording (DB write err: {e})");
                            persistent_status = Some((StatusLevel::Err, msg.clone()));
                            let _ = tx.send(Update::Status(StatusLevel::Err, msg));
                        }
                    }
                    if let Some(ref mut f) = transcript_file {
                        let ts_display = format_timestamp_hms(&ts);
                        if let Err(e) = writeln!(f, "[{ts_display}] {clean_line}")
                            .and_then(|()| f.flush())
                        {
                            let msg = format!("Recording (save write err: {e})");
                            persistent_status = Some((StatusLevel::Err, msg.clone()));
                            let _ = tx.send(Update::Status(StatusLevel::Err, msg));
                        }
                    }
                    if tx.send(Update::Utterance { ts, text: clean_line }).is_err() {
                        break;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    let msg = format!("Inference error: {e}");
                    persistent_status = Some((StatusLevel::Err, msg.clone()));
                    let _ = tx.send(Update::Status(StatusLevel::Err, msg));
                }
            }
        }

        if let Some((ref c, sid)) = db_session {
            let _ = db::end_session(c, sid, &db::now_iso());
        }

        let _ = tx.send(Update::Quit);
    })
}

/// Starts cpal audio capture and a processing thread.
/// Respects `paused` (flattening audio levels and discarding buffered audio
/// while paused so muted speech is never transcribed).
pub(crate) fn spawn_audio(
    tx: Sender<Update>,
    chunk_tx: SyncSender<Vec<i16>>,
    signals: WorkerSignals,
) -> Result<(cpal::Stream, u32, thread::JoinHandle<()>), String> {
    let WorkerSignals {
        running,
        paused,
        model_ready,
        busy_skipped,
    } = signals;
    let device = find_pipewire_device()?;
    let cap = resolve_input_config(&device);
    let sample_rate = cap.sample_rate;
    let channels = cap.channels;

    let chunk_samples = (sample_rate as usize).saturating_mul(CHUNK_SECS).max(1);
    let min_flush_samples = (sample_rate as usize / 2).max(1);
    let max_shared_samples = (sample_rate as usize).saturating_mul(MAX_BUFFER_SECS).max(1);
    let initial_cap = (sample_rate as usize / 10).clamp(1024, 65_536);

    let shared: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::with_capacity(initial_cap)));
    let shared_cb = shared.clone();
    let paused_cb = paused.clone();
    let tx_err = tx.clone();

    let stream = quiet_stderr(|| {
        device
            .build_input_stream(
                &cap.stream_config,
                move |data: &[i16], _| {
                    if paused_cb.load(Ordering::Acquire) {
                        return;
                    }
                    if let Ok(mut guard) = shared_cb.try_lock() {
                        append_downmixed_i16(&mut guard, data, channels, max_shared_samples);
                    }
                },
                move |e| {
                    let _ = tx_err.send(Update::Status(
                        StatusLevel::Err,
                        format!("Audio error: {e}"),
                    ));
                },
                None,
            )
            .map_err(|e| format!("failed to build audio stream: {e}"))
    })?;
    quiet_stderr(|| {
        stream
            .play()
            .map_err(|e| format!("failed to start audio stream: {e}"))
    })?;

    let handle = thread::spawn(move || {
        let mut chunk_buf: Vec<i16> = Vec::with_capacity(chunk_samples);
        let mut scratch: Vec<i16> = Vec::with_capacity(initial_cap);
        let mut level_last = Instant::now();

        while running.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(20));

            if paused.load(Ordering::Acquire) {
                // Deterministically drain any pre-pause samples and flatten VU meter.
                {
                    let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                    guard.clear();
                }
                chunk_buf.clear();
                if level_last.elapsed() >= LEVEL_INTERVAL {
                    let _ = tx.send(Update::Level(0.0));
                    level_last = Instant::now();
                }
                continue;
            }

            scratch.clear();
            {
                let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::swap(&mut *guard, &mut scratch);
            }

            if !scratch.is_empty() {
                if level_last.elapsed() >= LEVEL_INTERVAL {
                    let _ = tx.send(Update::Level(rms_i16(&scratch)));
                    level_last = Instant::now();
                }

                // Do not buffer or queue Whisper chunks until the model finishes loading.
                if model_ready.load(Ordering::Acquire) {
                    chunk_buf.extend_from_slice(&scratch);
                } else {
                    chunk_buf.clear();
                }
            }

            while chunk_buf.len() >= chunk_samples {
                let chunk: Vec<i16> = chunk_buf.drain(..chunk_samples).collect();
                match chunk_tx.try_send(chunk) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => {
                        busy_skipped.store(true, Ordering::Release);
                        let _ = tx.send(Update::Status(
                            StatusLevel::Warn,
                            "Whisper busy — skipping chunk".to_string(),
                        ));
                    }
                    Err(TrySendError::Disconnected(_)) => return,
                }
            }
        }

        if model_ready.load(Ordering::Acquire)
            && !paused.load(Ordering::Acquire)
            && chunk_buf.len() >= min_flush_samples
        {
            let _ = chunk_tx.try_send(chunk_buf);
        }
    });

    Ok((stream, sample_rate, handle))
}
