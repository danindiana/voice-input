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
use voice_ambient::config::{
    self, UserConfig, DEFAULT_SILENCE_MS, MAX_SILENCE_MS, MIN_SILENCE_MS,
};
use voice_ambient::whisper_infer;

use crate::record::{
    RecordOptions, BEEP_DURATION_SECS, BEEP_HIGH_HZ, BEEP_LOW_HZ, MAX_RECORD_SECS,
};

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

impl Mode {
    fn from_config_str(s: &str) -> Option<Self> {
        match s {
            "type" => Some(Mode::Type),
            "print" => Some(Mode::Print),
            "clip" => Some(Mode::Clip),
            "ambient" => Some(Mode::Ambient),
            _ => None,
        }
    }
}

#[derive(Parser, Debug)]
#[command(name = "voice-input", about = "Push-to-talk speech-to-text")]
pub(crate) struct Args {
    /// Output mode (default: config.toml or type)
    #[arg(long)]
    pub(crate) mode: Option<Mode>,

    /// Whisper model name (default: VOICE_WHISPER_MODEL env, config.toml, or large-v3)
    #[arg(long)]
    pub(crate) model: Option<String>,

    /// Override GGML model file path (default: ~/.cache/whisper/ggml-<model>.bin)
    #[arg(long)]
    pub(crate) model_path: Option<PathBuf>,

    /// Spoken language code or 'auto' (default: VOICE_WHISPER_LANG, config.toml, or en)
    #[arg(long)]
    pub(crate) lang: Option<String>,

    /// Automatically stop push-to-talk recording after trailing silence
    #[arg(long, conflicts_with = "no_auto_stop")]
    pub(crate) auto_stop: bool,

    /// Disable silence auto-stop (overrides auto_stop = true in config.toml)
    #[arg(long, conflicts_with = "auto_stop")]
    pub(crate) no_auto_stop: bool,

    /// Trailing silence duration in milliseconds for --auto-stop (300..=10000, default 1500)
    #[arg(long)]
    pub(crate) silence_ms: Option<u64>,

    /// After --mode=type, send Return keystroke (auto-submit)
    #[arg(long, conflicts_with = "no_submit")]
    pub(crate) submit: bool,

    /// Do not send Return after typing (overrides submit = true in config.toml)
    #[arg(long, conflicts_with = "submit")]
    pub(crate) no_submit: bool,

    /// [ambient] disable transcript auto-save
    #[arg(long, conflicts_with = "save")]
    pub(crate) no_save: bool,

    /// [ambient] enable transcript auto-save (overrides no_save = true in config.toml)
    #[arg(long, conflicts_with = "no_save")]
    pub(crate) save: bool,

    /// [ambient] SQLite DB path for session logging
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
}

impl Args {
    pub(crate) fn resolved_mode(&self, cfg: &UserConfig) -> Mode {
        self.mode
            .or_else(|| cfg.mode.as_deref().and_then(Mode::from_config_str))
            .unwrap_or(Mode::Type)
    }

    pub(crate) fn resolved_model_name(
        &self,
        env_model: Option<&str>,
        cfg: &UserConfig,
    ) -> String {
        self.model
            .clone()
            .or_else(|| env_model.filter(|s| !s.is_empty()).map(str::to_string))
            .or_else(|| cfg.model.clone())
            .unwrap_or_else(|| "large-v3".to_string())
    }

    pub(crate) fn resolved_model_path(
        &self,
        env_model: Option<&str>,
        cfg: &UserConfig,
    ) -> Option<PathBuf> {
        if self.model_path.is_some() {
            return self.model_path.clone();
        }
        // Explicit CLI --model or VOICE_WHISPER_MODEL overrides config.toml model_path.
        if self.model.is_some() || env_model.is_some_and(|s| !s.is_empty()) {
            return None;
        }
        cfg.model_path.as_ref().map(PathBuf::from)
    }

    pub(crate) fn resolved_language(&self, env_lang: Option<&str>, cfg: &UserConfig) -> String {
        self.lang
            .clone()
            .or_else(|| env_lang.filter(|s| !s.is_empty()).map(str::to_string))
            .or_else(|| cfg.language.clone())
            .unwrap_or_else(|| "en".to_string())
    }

    pub(crate) fn resolved_auto_stop(&self, cfg: &UserConfig) -> bool {
        if self.auto_stop {
            true
        } else if self.no_auto_stop {
            false
        } else {
            cfg.auto_stop.unwrap_or(false)
        }
    }

    pub(crate) fn resolved_submit(&self, cfg: &UserConfig) -> bool {
        if self.submit {
            true
        } else if self.no_submit {
            false
        } else {
            cfg.submit.unwrap_or(false)
        }
    }

    pub(crate) fn resolved_no_save(&self, cfg: &UserConfig) -> bool {
        if self.no_save {
            true
        } else if self.save {
            false
        } else {
            cfg.no_save.unwrap_or(false)
        }
    }

    pub(crate) fn resolved_silence_ms(&self, cfg: &UserConfig) -> Result<u64, String> {
        let ms = self
            .silence_ms
            .or(cfg.silence_ms)
            .unwrap_or(DEFAULT_SILENCE_MS);
        if !(MIN_SILENCE_MS..=MAX_SILENCE_MS).contains(&ms) {
            return Err(format!(
                "invalid --silence-ms {ms}: expected {MIN_SILENCE_MS}..={MAX_SILENCE_MS}"
            ));
        }
        Ok(ms)
    }
}

pub(crate) fn die(msg: &str) -> ! {
    eprintln!("[voice-input] Error: {msg}");
    std::process::exit(1);
}

fn main() {
    let args = Args::parse();
    let cfg = config::load_config();

    let env_model = env::var("VOICE_WHISPER_MODEL").ok();
    let env_lang = env::var("VOICE_WHISPER_LANG").ok();

    let mode = args.resolved_mode(&cfg);
    let model_name = args.resolved_model_name(env_model.as_deref(), &cfg);
    let language = args.resolved_language(env_lang.as_deref(), &cfg);
    let model_path = args.resolved_model_path(env_model.as_deref(), &cfg);
    let db = args
        .db
        .clone()
        .or_else(|| cfg.db.as_ref().map(PathBuf::from));
    let submit = args.resolved_submit(&cfg);
    let no_save = args.resolved_no_save(&cfg);
    let auto_stop = args.resolved_auto_stop(&cfg);
    let silence_ms = args.resolved_silence_ms(&cfg).unwrap_or_else(|e| die(&e));

    if let Err(e) = whisper_infer::validate_language(&language) {
        die(&e);
    }

    // Validate model name / path up front before execing ambient or recording.
    let explicit_model_path: Option<&str> = if let Some(ref mp) = model_path {
        let Some(mp_str) = mp.to_str() else {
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

    if mode == Mode::Ambient {
        ambient::run_ambient(
            &model_name,
            model_path.as_deref(),
            &language,
            db.as_deref(),
            no_save,
        );
    }

    // Beep: low tone → recording starts
    record::play_beep(BEEP_LOW_HZ, BEEP_DURATION_SECS);

    if auto_stop {
        eprintln!(
            "[voice-input] Recording… pause {}ms or press Enter to stop (max {}s)",
            silence_ms, MAX_RECORD_SECS
        );
    } else {
        eprintln!(
            "[voice-input] Recording… press Enter to stop (auto-stop at {}s)",
            MAX_RECORD_SECS
        );
    }

    let (samples, sample_rate) = record::record_samples(RecordOptions {
        auto_stop,
        silence_ms,
    })
    .unwrap_or_else(|e| die(&format!("audio capture failed: {e}")));

    // Beep: high tone → recording stopped
    record::play_beep(BEEP_HIGH_HZ, BEEP_DURATION_SECS);

    eprintln!(
        "[voice-input] Transcribing ({} samples at {} Hz, lang={})…",
        samples.len(),
        sample_rate,
        language
    );

    let ctx = if let Some(mp_str) = explicit_model_path {
        whisper_infer::try_load_ctx(mp_str).unwrap_or_else(|e| die(&e))
    } else {
        whisper_infer::try_load_ctx_with_fallback(&model_name).unwrap_or_else(|e| die(&e))
    };

    let raw_text = whisper_infer::transcribe_i16_rate(
        &ctx,
        &samples,
        sample_rate,
        Some(&language),
        false,
    )
    .unwrap_or_else(|e| die(&e))
    .unwrap_or_default();
    let content = output::prepare_transcript(mode, &raw_text);

    if content.is_empty() {
        eprintln!("[voice-input] No transcription");
        return;
    }

    if let Err(e) = output::dispatch_output(mode, submit, &content) {
        die(&e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_defaults_flags_and_config_precedence() {
        let empty = UserConfig::default();
        let args = Args::try_parse_from(["voice-input"]).unwrap();
        assert_eq!(args.resolved_mode(&empty), Mode::Type);
        assert_eq!(args.resolved_model_name(None, &empty), "large-v3");
        assert_eq!(args.resolved_language(None, &empty), "en");
        assert_eq!(args.resolved_silence_ms(&empty).unwrap(), DEFAULT_SILENCE_MS);
        assert!(!args.auto_stop);
        assert!(!args.submit);
        assert!(!args.no_save);

        let cfg = UserConfig {
            mode: Some("clip".to_string()),
            model: Some("medium".to_string()),
            model_path: Some("/opt/cfg.bin".to_string()),
            language: Some("auto".to_string()),
            auto_stop: Some(true),
            submit: Some(true),
            no_save: Some(true),
            silence_ms: Some(1200),
            ..UserConfig::default()
        };
        assert_eq!(args.resolved_mode(&cfg), Mode::Clip);
        assert_eq!(args.resolved_model_name(None, &cfg), "medium");
        assert_eq!(
            args.resolved_model_path(None, &cfg),
            Some(PathBuf::from("/opt/cfg.bin"))
        );
        assert_eq!(args.resolved_model_path(Some("small"), &cfg), None);
        assert_eq!(args.resolved_language(None, &cfg), "auto");
        assert_eq!(args.resolved_silence_ms(&cfg).unwrap(), 1200);
        assert!(args.resolved_auto_stop(&cfg));
        assert!(args.resolved_submit(&cfg));
        assert!(args.resolved_no_save(&cfg));

        // Negating flags override true booleans from config.toml
        let negated = Args::try_parse_from([
            "voice-input",
            "--no-auto-stop",
            "--no-submit",
            "--save",
            "--model",
            "small",
        ])
        .unwrap();
        assert!(!negated.resolved_auto_stop(&cfg));
        assert!(!negated.resolved_submit(&cfg));
        assert!(!negated.resolved_no_save(&cfg));
        assert_eq!(negated.resolved_model_path(None, &cfg), None);

        let explicit = Args::try_parse_from([
            "voice-input",
            "--mode",
            "ambient",
            "--model",
            "small",
            "--lang",
            "ja",
            "--auto-stop",
            "--silence-ms",
            "900",
            "--no-save",
            "--db",
            "/tmp/test.db",
        ])
        .unwrap();
        assert_eq!(explicit.resolved_mode(&cfg), Mode::Ambient);
        assert_eq!(explicit.resolved_model_name(Some("base"), &cfg), "small");
        assert_eq!(explicit.resolved_language(Some("fr"), &cfg), "ja");
        assert_eq!(explicit.resolved_silence_ms(&cfg).unwrap(), 900);
        assert!(explicit.auto_stop);
        assert!(explicit.no_save);
        assert_eq!(explicit.db, Some(PathBuf::from("/tmp/test.db")));

        let bad_silence =
            Args::try_parse_from(["voice-input", "--silence-ms", "50"]).unwrap();
        assert!(bad_silence.resolved_silence_ms(&empty).is_err());
    }
}
