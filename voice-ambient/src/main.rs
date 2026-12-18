mod ambient;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use voice_ambient::terminal::{
    install_shutdown_signal_handler, restore_terminal, shutdown_requested, TerminalGuard,
};
use voice_ambient::theme::{self, THEMES};
use voice_ambient::whisper_infer;

use crate::ambient::app::{App, StatusLevel, Update};
use crate::ambient::{db, ui, worker};

#[derive(Parser, Debug, PartialEq)]
#[command(name = "voice-ambient", about = "Continuous ambient transcription TUI")]
struct Args {
    /// Whisper model name (default: VOICE_WHISPER_MODEL env or large-v3)
    #[arg(long)]
    model: Option<String>,

    /// Explicit GGML model file path (disables model-size fallback)
    #[arg(long)]
    model_path: Option<PathBuf>,

    /// SQLite database path for session logging
    #[arg(long)]
    db: Option<String>,

    /// Disable plain-text transcript auto-save
    #[arg(long)]
    no_save: bool,
}

impl Args {
    fn resolved_model_name(&self, env_model: Option<String>) -> String {
        self.model
            .clone()
            .or_else(|| env_model.filter(|s| !s.is_empty()))
            .unwrap_or_else(|| "large-v3".to_string())
    }
}

fn is_plain_key(mods: KeyModifiers) -> bool {
    !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

fn main() -> io::Result<()> {
    let args = Args::parse();
    let model_name = args.resolved_model_name(std::env::var("VOICE_WHISPER_MODEL").ok());

    // Validate CLI paths and model identifiers up front before entering raw mode.
    if let Some(ref mp) = args.model_path {
        let Some(mp_str) = mp.to_str() else {
            eprintln!("[voice-ambient] Error: model path is not valid UTF-8");
            std::process::exit(1);
        };
        if let Err(e) = whisper_infer::validate_model_path(mp_str) {
            eprintln!("[voice-ambient] Error: {e}");
            std::process::exit(1);
        }
    } else if let Err(e) = whisper_infer::validate_model_name(&model_name) {
        eprintln!("[voice-ambient] Error: {e}");
        std::process::exit(1);
    }
    if let Some(ref db_path) = args.db {
        if let Err(e) = db::validate_db_path(db_path) {
            eprintln!("[voice-ambient] Error: {e}");
            std::process::exit(1);
        }
    }

    // ── Channels & audio capture (before raw mode so audio errors print cleanly)
    let (tx, rx): (Sender<Update>, Receiver<Update>) = mpsc::channel();
    let (chunk_tx, chunk_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(2);
    let running = Arc::new(AtomicBool::new(true));
    let busy_skipped = Arc::new(AtomicBool::new(false));

    let (stream, sample_rate, audio_handle) = match worker::spawn_audio(
        tx.clone(),
        chunk_tx,
        running.clone(),
        busy_skipped.clone(),
    ) {
        Ok(parts) => parts,
        Err(e) => {
            eprintln!("[voice-ambient] Error: {e}");
            std::process::exit(1);
        }
    };

    // ── Panic hook & POSIX signal handler ─────────────────────────────────────
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        original_hook(info);
    }));
    let _shutdown_flag = install_shutdown_signal_handler();

    // Enter TUI BEFORE spawning whisper thread so non-TTY failures never leave
    // an unjoined model-loading thread running in the background.
    let mut term_guard = match TerminalGuard::enter() {
        Ok(g) => g,
        Err(e) => {
            running.store(false, Ordering::Release);
            drop(stream);
            let _ = audio_handle.join();
            eprintln!("[voice-ambient] Error: could not initialize terminal: {e}");
            std::process::exit(1);
        }
    };

    // ── Whisper inference thread ──────────────────────────────────────────────
    let whisper_handle = worker::spawn_whisper(
        worker::WhisperWorkerConfig {
            model_name,
            model_path: args.model_path,
            sample_rate,
            db_path: args.db.clone(),
            save_transcript: !args.no_save,
        },
        chunk_rx,
        tx,
        running.clone(),
        busy_skipped,
    );

    let mut app = App::new(args.db, None);

    let loop_result: io::Result<()> = (|| {
        'main: loop {
            if shutdown_requested() {
                break;
            }

            loop {
                match rx.try_recv() {
                    Ok(Update::Status(level, msg)) => app.set_status(level, msg),
                    Ok(Update::FatalError(msg)) => {
                        app.fatal_error = true;
                        app.set_status(StatusLevel::Err, msg);
                    }
                    Ok(Update::Level(rms)) => app.push_level(rms),
                    Ok(Update::Utterance { ts, text }) => app.push_utterance(ts, text),
                    Ok(Update::SavePath(path)) => app.transcript_path = path,
                    Ok(Update::DbDisabled) => app.db_path = None,
                    Ok(Update::Quit) => break 'main,
                    Err(_) => break,
                }
            }

            if !app.fatal_error && app.last_blink.elapsed() > Duration::from_millis(500) {
                app.blink = !app.blink;
                app.last_blink = Instant::now();
            }

            term_guard.terminal_mut().draw(|f| ui::ui(f, &app))?;

            if event::poll(Duration::from_millis(50))? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Release {
                        continue;
                    }
                    if matches!(k.code, KeyCode::Char('c' | 'C'))
                        && k.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        break;
                    }
                    if is_plain_key(k.modifiers) {
                        match k.code {
                            KeyCode::Char('q' | 'Q') | KeyCode::Esc => break,
                            KeyCode::Char('t' | 'T') => {
                                app.theme_idx = (app.theme_idx + 1) % THEMES.len();
                                theme::save_theme_idx(app.theme_idx);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        Ok(())
    })();

    // ── Cleanup (always runs on normal quit, signal, or render error) ─────────
    running.store(false, Ordering::Release);
    drop(stream);
    let _ = audio_handle.join();

    let restore_result = term_guard.restore();

    // Wait for whisper thread to finish current transcription and close DB cleanly.
    let _ = whisper_handle.join();

    loop_result.and(restore_result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_all_flags() {
        let args = Args::try_parse_from([
            "voice-ambient",
            "--model",
            "medium",
            "--model-path",
            "/tmp/custom.bin",
            "--db",
            "/tmp/sessions.db",
            "--no-save",
        ])
        .unwrap();
        assert_eq!(args.model.as_deref(), Some("medium"));
        assert_eq!(args.model_path, Some(PathBuf::from("/tmp/custom.bin")));
        assert_eq!(args.db.as_deref(), Some("/tmp/sessions.db"));
        assert!(args.no_save);
    }

    #[test]
    fn model_resolution_priority() {
        let args = Args::try_parse_from(["voice-ambient"]).unwrap();
        assert_eq!(args.resolved_model_name(None), "large-v3");
        assert_eq!(args.resolved_model_name(Some(String::new())), "large-v3");
        assert_eq!(
            args.resolved_model_name(Some("small".to_string())),
            "small"
        );

        let args_flag = Args::try_parse_from(["voice-ambient", "--model", "base"]).unwrap();
        assert_eq!(
            args_flag.resolved_model_name(Some("small".to_string())),
            "base"
        );
    }

    #[test]
    fn plain_key_modifier_check() {
        assert!(is_plain_key(KeyModifiers::NONE));
        assert!(is_plain_key(KeyModifiers::SHIFT));
        assert!(!is_plain_key(KeyModifiers::CONTROL));
        assert!(!is_plain_key(KeyModifiers::ALT));
    }
}
