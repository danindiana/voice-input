/// voice-input — push-to-talk speech-to-text using in-process whisper-rs inference.
///
/// Records from the PipeWire ALSA virtual device (preferring UC03's native 32 kHz mono),
/// resamples to 16 kHz, and transcribes with whisper.cpp via whisper-rs.
mod ambient;
mod output;
mod record;

use std::env;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use voice_ambient::whisper_infer;

use crate::record::{BEEP_DURATION_SECS, BEEP_HIGH_HZ, BEEP_LOW_HZ, MAX_RECORD_SECS};

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Type transcript into active window (default)
    Type,
    /// Print transcript to stdout
    Print,
    /// Copy transcript to clipboard
    Clip,
    /// Launch continuous ambient mode TUI
    Ambient,
}

#[derive(Parser, Debug)]
#[command(name = "voice-input", about = "Push-to-talk speech-to-text")]
pub(crate) struct Args {
    #[arg(long, default_value = "type")]
    pub(crate) mode: Mode,

    /// Whisper model name (default: VOICE_WHISPER_MODEL env or large-v3)
    #[arg(long)]
    pub(crate) model: Option<String>,

    /// Override GGML model file path (default: ~/.cache/whisper/ggml-<model>.bin)
    #[arg(long)]
    pub(crate) model_path: Option<PathBuf>,

    /// After --mode=type, send Return keystroke (auto-submit)
    #[arg(long)]
    pub(crate) submit: bool,

    /// [ambient] disable transcript auto-save
    #[arg(long)]
    pub(crate) no_save: bool,

    /// [ambient] SQLite DB path for session logging
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
}

impl Args {
    pub(crate) fn resolved_model_name(&self, env_model: Option<String>) -> String {
        self.model
            .clone()
            .or_else(|| env_model.filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "large-v3".to_string())
    }
}

pub(crate) fn die(msg: &str) -> ! {
    eprintln!("[voice-input] Error: {msg}");
    std::process::exit(1);
}

fn main() {
    let args = Args::parse();
    let model_name = args.resolved_model_name(env::var("VOICE_WHISPER_MODEL").ok());

    // Validate model name / path up front before execing ambient or recording.
    let explicit_model_path: Option<&str> = if let Some(ref model_path) = args.model_path {
        let Some(mp_str) = model_path.to_str() else {
            die("whisper model path is not valid UTF-8");
        };
        if let Err(e) = whisper_infer::validate_model_path(mp_str) {
            die(&e);
        }
        Some(mp_str)
    } else {
        if let Err(e) = whisper_infer::validate_model_name(&model_name) {
            die(&e);
        }
        None
    };

    if args.mode == Mode::Ambient {
        ambient::run_ambient(&args, &model_name);
    }

    // Beep: low tone → recording starts
    record::play_beep(BEEP_LOW_HZ, BEEP_DURATION_SECS);

    eprintln!(
        "[voice-input] Recording… press Enter to stop (auto-stop at {}s)",
        MAX_RECORD_SECS
    );

    let (samples, sample_rate) =
        record::record_samples().unwrap_or_else(|e| die(&format!("audio capture failed: {e}")));

    // Beep: high tone → recording stopped
    record::play_beep(BEEP_HIGH_HZ, BEEP_DURATION_SECS);

    eprintln!(
        "[voice-input] Transcribing ({} samples at {} Hz)…",
        samples.len(),
        sample_rate
    );

    let ctx = if let Some(mp_str) = explicit_model_path {
        whisper_infer::try_load_ctx(mp_str).unwrap_or_else(|e| die(&e))
    } else {
        whisper_infer::try_load_ctx_with_fallback(&model_name).unwrap_or_else(|e| die(&e))
    };

    let raw_text = whisper_infer::transcribe_i16_rate(&ctx, &samples, sample_rate, false)
        .unwrap_or_else(|e| die(&e))
        .unwrap_or_default();
    let content = output::prepare_transcript(args.mode, &raw_text);

    if content.is_empty() {
        eprintln!("[voice-input] No transcription");
        return;
    }

    if let Err(e) = output::dispatch_output(args.mode, args.submit, &content) {
        die(&e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_defaults_and_flags() {
        let args = Args::try_parse_from(["voice-input"]).unwrap();
        assert_eq!(args.mode, Mode::Type);
        assert_eq!(args.resolved_model_name(None), "large-v3");
        assert!(args.model_path.is_none());
        assert!(!args.submit);
        assert!(!args.no_save);
        assert!(args.db.is_none());

        let args = Args::try_parse_from([
            "voice-input",
            "--mode",
            "ambient",
            "--model",
            "small",
            "--no-save",
            "--db",
            "/tmp/test.db",
        ])
        .unwrap();
        assert_eq!(args.mode, Mode::Ambient);
        assert_eq!(args.resolved_model_name(Some("base".to_string())), "small");
        assert!(args.no_save);
        assert_eq!(args.db, Some(PathBuf::from("/tmp/test.db")));
    }
}
