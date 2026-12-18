mod ambient;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arboard::Clipboard;
use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use voice_ambient::clipboard;
use voice_ambient::config::{self, UserConfig};
use voice_ambient::terminal::{
    install_shutdown_signal_handler, restore_terminal, shutdown_requested, TerminalGuard,
};
use voice_ambient::theme::{self, THEMES};
use voice_ambient::whisper_infer;

use crate::ambient::app::{App, StatusLevel, Tab, Update};
use crate::ambient::{db, ui, worker};

#[derive(Parser, Debug, PartialEq)]
#[command(name = "voice-ambient", about = "Continuous ambient transcription TUI")]
struct Args {
    /// Whisper model name (default: VOICE_WHISPER_MODEL env, config.toml, or large-v3)
    #[arg(long)]
    model: Option<String>,

    /// Explicit GGML model file path (disables model-size fallback)
    #[arg(long)]
    model_path: Option<PathBuf>,

    /// Spoken language code or 'auto' (default: VOICE_WHISPER_LANG, config.toml, or en)
    #[arg(long)]
    lang: Option<String>,

    /// SQLite database path for session logging
    #[arg(long)]
    db: Option<String>,

    /// Disable plain-text transcript auto-save
    #[arg(long, conflicts_with = "save")]
    no_save: bool,

    /// Force plain-text transcript auto-save on (overrides no_save in config.toml)
    #[arg(long, conflicts_with = "no_save")]
    save: bool,

    /// Start on the SQLite History tab (requires --db or configured db)
    #[arg(long)]
    history: bool,
}

impl Args {
    fn resolved_model_name(&self, env_model: Option<&str>, cfg: &UserConfig) -> String {
        self.model
            .clone()
            .or_else(|| env_model.filter(|s| !s.is_empty()).map(str::to_string))
            .or_else(|| cfg.model.clone())
            .unwrap_or_else(|| "large-v3".to_string())
    }

    fn resolved_model_path(&self, env_model: Option<&str>, cfg: &UserConfig) -> Option<PathBuf> {
        if self.model_path.is_some() {
            return self.model_path.clone();
        }
        // Explicit CLI --model or VOICE_WHISPER_MODEL overrides config.toml model_path.
        if self.model.is_some() || env_model.is_some_and(|s| !s.is_empty()) {
            return None;
        }
        cfg.model_path.as_ref().map(PathBuf::from)
    }

    fn resolved_language(&self, env_lang: Option<&str>, cfg: &UserConfig) -> String {
        self.lang
            .clone()
            .or_else(|| env_lang.filter(|s| !s.is_empty()).map(str::to_string))
            .or_else(|| cfg.language.clone())
            .unwrap_or_else(|| "en".to_string())
    }

    fn resolved_no_save(&self, cfg: &UserConfig) -> bool {
        if self.no_save {
            true
        } else if self.save {
            false
        } else {
            cfg.no_save.unwrap_or(false)
        }
    }
}

fn is_plain_key(mods: KeyModifiers) -> bool {
    !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

fn copy_with_toast(app: &mut App, text: Option<String>, label: &str, clip: &mut Option<Clipboard>) {
    let Some(content) = text else {
        app.set_toast("Nothing to copy");
        return;
    };
    match clipboard::copy_text(&content, Some(clip)) {
        Ok(_) => app.set_toast(format!("Copied {label}")),
        Err(e) => app.set_toast(format!("Copy failed: {e}")),
    }
}

/// Processes a single key press in `voice-ambient`. Returns `true` if the app should quit.
fn handle_key_event(
    app: &mut App,
    code: KeyCode,
    mods: KeyModifiers,
    paused_flag: &AtomicBool,
    clip_holder: &mut Option<Clipboard>,
) -> bool {
    if matches!(code, KeyCode::Char('c' | 'C')) && mods.contains(KeyModifiers::CONTROL) {
        return true;
    }

    if app.show_help {
        if matches!(code, KeyCode::Esc | KeyCode::Char('?' | 'q' | 'Q')) {
            app.show_help = false;
        }
        return false;
    }

    if app.active_tab == Tab::Live && app.searching {
        match code {
            KeyCode::Enter => app.searching = false,
            KeyCode::Esc => {
                app.searching = false;
                app.search_query.clear();
                app.scroll_offset = 0;
            }
            KeyCode::Backspace => {
                app.search_query.pop();
                app.scroll_offset = 0;
            }
            KeyCode::Char('u' | 'U') if mods.contains(KeyModifiers::CONTROL) => {
                app.search_query.clear();
                app.scroll_offset = 0;
            }
            KeyCode::Char(c) if is_plain_key(mods) => app.push_search_char(c),
            _ => {}
        }
        return false;
    }

    if !is_plain_key(mods) && matches!(code, KeyCode::Char(_)) {
        return false;
    }

    match code {
        KeyCode::Char('q' | 'Q') => return true,
        KeyCode::Esc => {
            if app.active_tab == Tab::Live && !app.search_query.is_empty() {
                app.search_query.clear();
                app.scroll_offset = 0;
            } else {
                return true;
            }
        }
        KeyCode::Char('?') => app.show_help = !app.show_help,
        KeyCode::Char('t' | 'T') => {
            app.theme_idx = (app.theme_idx + 1) % THEMES.len();
            theme::save_theme_idx(app.theme_idx);
        }
        KeyCode::Char(' ' | 'p' | 'P') => {
            app.paused = !app.paused;
            paused_flag.store(app.paused, Ordering::Release);
            app.set_toast(if app.paused { "Recording paused" } else { "Recording resumed" });
        }
        KeyCode::Tab => {
            app.active_tab = match app.active_tab {
                Tab::Live => {
                    app.refresh_history();
                    Tab::History
                }
                Tab::History => Tab::Live,
            };
        }
        KeyCode::Char('/') if app.active_tab == Tab::Live => {
            app.searching = true;
        }
        KeyCode::Up => match app.active_tab {
            Tab::Live => app.scroll_up(1),
            Tab::History => app.select_history_session(app.history_cursor.saturating_sub(1)),
        },
        KeyCode::Down => match app.active_tab {
            Tab::Live => app.scroll_down(1),
            Tab::History => app.select_history_session(app.history_cursor.saturating_add(1)),
        },
        KeyCode::PageUp => match app.active_tab {
            Tab::Live => app.scroll_up(10),
            Tab::History => {
                let clamped = app.history_scroll.min(app.history_max_scroll.get());
                app.history_scroll = clamped.saturating_sub(10);
            }
        },
        KeyCode::PageDown => match app.active_tab {
            Tab::Live => app.scroll_down(10),
            Tab::History => {
                let max_scroll = app.history_max_scroll.get();
                app.history_scroll = app.history_scroll.saturating_add(10).min(max_scroll);
            }
        },
        KeyCode::Home => match app.active_tab {
            Tab::Live => app.scroll_to_top(),
            Tab::History => app.history_scroll = 0,
        },
        KeyCode::End => match app.active_tab {
            Tab::Live => app.scroll_to_bottom(),
            Tab::History => app.history_scroll = app.history_max_scroll.get(),
        },
        KeyCode::Char('r' | 'R') if app.active_tab == Tab::History => {
            app.refresh_history();
            app.set_toast("Refreshed history");
        }
        KeyCode::Char('y') => match app.active_tab {
            Tab::Live => {
                let text = app.focused_utterance_text();
                copy_with_toast(app, text, "utterance", clip_holder);
            }
            Tab::History => {
                let text = app.selected_history_text();
                copy_with_toast(app, text, "session", clip_holder);
            }
        },
        KeyCode::Char('Y') => match app.active_tab {
            Tab::Live => {
                let text = app.all_live_text();
                copy_with_toast(app, text, "full transcript", clip_holder);
            }
            Tab::History => {
                let text = app.selected_history_text();
                copy_with_toast(app, text, "session", clip_holder);
            }
        },
        _ => {}
    }

    false
}

fn main() -> io::Result<()> {
    let args = Args::parse();
    let cfg = config::load_config();
    let env_model = std::env::var("VOICE_WHISPER_MODEL").ok();
    let env_lang = std::env::var("VOICE_WHISPER_LANG").ok();
    let model_name = args.resolved_model_name(env_model.as_deref(), &cfg);
    let language = args.resolved_language(env_lang.as_deref(), &cfg);
    let model_path = args.resolved_model_path(env_model.as_deref(), &cfg);
    let db_path = args.db.clone().or_else(|| cfg.db.clone());
    let no_save = args.resolved_no_save(&cfg);

    // Validate CLI/config paths, model, and language up front before entering raw mode.
    if let Err(e) = whisper_infer::validate_language(&language) {
        eprintln!("[voice-ambient] Error: {e}");
        std::process::exit(1);
    }
    if let Some(ref mp) = model_path {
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
    if let Some(ref db_p) = db_path {
        if let Err(e) = db::validate_db_path(db_p) {
            eprintln!("[voice-ambient] Error: {e}");
            std::process::exit(1);
        }
    }

    // ── Channels & audio capture (before raw mode so audio errors print cleanly)
    let (tx, rx): (Sender<Update>, Receiver<Update>) = mpsc::channel();
    let (chunk_tx, chunk_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(2);
    let running = Arc::new(AtomicBool::new(true));
    let paused = Arc::new(AtomicBool::new(false));
    let model_ready = Arc::new(AtomicBool::new(false));
    let busy_skipped = Arc::new(AtomicBool::new(false));

    let (stream, sample_rate, audio_handle) = match worker::spawn_audio(
        tx.clone(),
        chunk_tx,
        worker::WorkerSignals {
            running: running.clone(),
            paused: paused.clone(),
            model_ready: model_ready.clone(),
            busy_skipped: busy_skipped.clone(),
        },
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
            model_path,
            language,
            sample_rate,
            db_path: db_path.clone(),
            save_transcript: !no_save,
        },
        chunk_rx,
        tx,
        worker::WorkerSignals {
            running: running.clone(),
            paused: paused.clone(),
            model_ready,
            busy_skipped,
        },
    );

    let mut app = App::new(db_path, None);
    if args.history {
        app.active_tab = Tab::History;
        app.refresh_history();
    }
    let mut clip_holder: Option<Clipboard> = None;

    let loop_result: io::Result<()> = (|| {
        'main: loop {
            if shutdown_requested() {
                break;
            }

            loop {
                match rx.try_recv() {
                    Ok(Update::Status(level, msg)) => app.set_status(level, msg),
                    Ok(Update::LoadedInfo {
                        backend,
                        model,
                        sample_rate,
                        language,
                    }) => {
                        let khz = sample_rate / 1000;
                        app.backend_badge =
                            Some(format!("{backend} · {model} · {khz}kHz · {language}"));
                    }
                    Ok(Update::FatalError(msg)) => {
                        app.fatal_error = true;
                        app.set_status(StatusLevel::Err, msg);
                    }
                    Ok(Update::Level(rms)) => app.push_level(rms),
                    Ok(Update::Utterance { ts, text }) => app.push_utterance(ts, text),
                    Ok(Update::SavePath(path)) => app.transcript_path = path,
                    Ok(Update::DbDisabled) => app.clear_history_for_disabled_db(),
                    Ok(Update::Quit) => break 'main,
                    Err(_) => break,
                }
            }

            if !app.fatal_error && !app.paused && app.last_blink.elapsed() > Duration::from_millis(500)
            {
                app.blink = !app.blink;
                app.last_blink = Instant::now();
            }

            term_guard.terminal_mut().draw(|f| ui::ui(f, &app))?;

            if event::poll(Duration::from_millis(50))? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Release {
                        continue;
                    }
                    if handle_key_event(&mut app, k.code, k.modifiers, &paused, &mut clip_holder) {
                        break;
                    }
                }
            }
        }
        Ok(())
    })();

    running.store(false, Ordering::Release);
    drop(stream);
    let _ = audio_handle.join();

    let restore_result = term_guard.restore();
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
            "--lang",
            "auto",
            "--db",
            "/tmp/sessions.db",
            "--no-save",
            "--history",
        ])
        .unwrap();
        assert_eq!(args.model.as_deref(), Some("medium"));
        assert_eq!(args.model_path, Some(PathBuf::from("/tmp/custom.bin")));
        assert_eq!(args.lang.as_deref(), Some("auto"));
        assert_eq!(args.db.as_deref(), Some("/tmp/sessions.db"));
        assert!(args.no_save);
        assert!(args.history);
    }

    #[test]
    fn model_and_language_resolution_priority() {
        let cfg = UserConfig {
            model: Some("medium".to_string()),
            model_path: Some("/opt/from-config.bin".to_string()),
            language: Some("es".to_string()),
            no_save: Some(true),
            ..UserConfig::default()
        };
        let args = Args::try_parse_from(["voice-ambient"]).unwrap();
        assert_eq!(args.resolved_model_name(None, &UserConfig::default()), "large-v3");
        assert_eq!(args.resolved_model_name(None, &cfg), "medium");
        assert_eq!(args.resolved_model_name(Some("small"), &cfg), "small");
        // config.toml model_path applies when neither CLI --model nor env is set
        assert_eq!(
            args.resolved_model_path(None, &cfg),
            Some(PathBuf::from("/opt/from-config.bin"))
        );
        // VOICE_WHISPER_MODEL overrides config.toml model_path
        assert_eq!(args.resolved_model_path(Some("small"), &cfg), None);
        // Explicit CLI --model overrides config.toml model_path
        let cli_model = Args::try_parse_from(["voice-ambient", "--model", "small"]).unwrap();
        assert_eq!(cli_model.resolved_model_path(None, &cfg), None);
        // --save overrides config.toml no_save = true
        assert!(args.resolved_no_save(&cfg));
        let save_override = Args::try_parse_from(["voice-ambient", "--save"]).unwrap();
        assert!(!save_override.resolved_no_save(&cfg));

        assert_eq!(args.resolved_language(None, &UserConfig::default()), "en");
        assert_eq!(args.resolved_language(None, &cfg), "es");
        assert_eq!(args.resolved_language(Some("auto"), &cfg), "auto");
    }

    #[test]
    fn handle_key_event_pause_search_help_and_tab() {
        let mut app = App::with_theme(None, None, 0);
        let paused = AtomicBool::new(false);
        let mut clip: Option<Clipboard> = None;

        // Pause toggle via Space and p
        assert!(!handle_key_event(&mut app, KeyCode::Char(' '), KeyModifiers::NONE, &paused, &mut clip));
        assert!(app.paused && paused.load(Ordering::Acquire));
        assert!(!handle_key_event(&mut app, KeyCode::Char('p'), KeyModifiers::NONE, &paused, &mut clip));
        assert!(!app.paused && !paused.load(Ordering::Acquire));

        // Help overlay opens with ? and closes with Esc without quitting
        assert!(!handle_key_event(&mut app, KeyCode::Char('?'), KeyModifiers::NONE, &paused, &mut clip));
        assert!(app.show_help);
        assert!(!handle_key_event(&mut app, KeyCode::Esc, KeyModifiers::NONE, &paused, &mut clip));
        assert!(!app.show_help);

        // Search mode captures 'q' as query text instead of quitting
        assert!(!handle_key_event(&mut app, KeyCode::Char('/'), KeyModifiers::NONE, &paused, &mut clip));
        assert!(app.searching);
        assert!(!handle_key_event(&mut app, KeyCode::Char('q'), KeyModifiers::NONE, &paused, &mut clip));
        assert_eq!(app.search_query, "q");
        assert!(!handle_key_event(&mut app, KeyCode::Esc, KeyModifiers::NONE, &paused, &mut clip));
        assert!(!app.searching && app.search_query.is_empty());

        // Tab switches to History; End + PageUp must not get stuck at usize::MAX
        assert!(!handle_key_event(&mut app, KeyCode::Tab, KeyModifiers::NONE, &paused, &mut clip));
        assert_eq!(app.active_tab, Tab::History);
        app.history_max_scroll.set(25);
        assert!(!handle_key_event(&mut app, KeyCode::End, KeyModifiers::NONE, &paused, &mut clip));
        assert_eq!(app.history_scroll, 25);
        assert!(!handle_key_event(&mut app, KeyCode::PageUp, KeyModifiers::NONE, &paused, &mut clip));
        assert_eq!(app.history_scroll, 15);
        assert!(!handle_key_event(&mut app, KeyCode::Tab, KeyModifiers::NONE, &paused, &mut clip));
        assert_eq!(app.active_tab, Tab::Live);

        // q quits cleanly
        assert!(handle_key_event(&mut app, KeyCode::Char('q'), KeyModifiers::NONE, &paused, &mut clip));
    }
}
