mod actions;
mod checks;
mod command;
mod state;
mod ui;

use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

use arboard::Clipboard;
use crossterm::event::{self, Event, KeyEventKind};
use voice_ambient::terminal::{
    install_shutdown_signal_handler, restore_terminal, shutdown_requested, TerminalGuard,
};
use voice_ambient::{config, text, theme};

use crate::state::{handle_key, App, WizardAction};

fn panic_log_path() -> std::path::PathBuf {
    if let Some(home) = text::home_dir() {
        let dir = home.join(".local/share/voice-input");
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("voice-wizard-panic.log");
    }
    std::env::temp_dir().join(format!("voice-wizard-{}.log", std::process::id()))
}

fn main() -> io::Result<()> {
    // Load persistent config and run checks before raw mode so any cpal/libc
    // stderr goes to the terminal cleanly.
    let cfg = config::load_config();
    let check_results = checks::run_checks(&cfg);

    // Restore terminal on panic and log timestamped details so silent exits are diagnosable.
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(panic_log_path())
        {
            use io::Write;
            let ts = chrono::Utc::now().to_rfc3339();
            let _ = writeln!(f, "[{ts}] [panic] {info}");
        }
        original_hook(info);
    }));

    let _shutdown_flag = install_shutdown_signal_handler();

    // Attempt to enter raw mode — fail loudly with a hint if stdout is not a TTY.
    let mut term_guard = match TerminalGuard::enter() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("voice-wizard: could not initialize terminal: {e}");
            eprintln!("  (must be run in an interactive terminal, not piped/backgrounded)");
            std::process::exit(1);
        }
    };

    let mut app = App::from_config(check_results, &cfg);
    // Keep arboard Clipboard alive across events so X11 selection ownership
    // does not vanish when do_copy() returns (if no external helper was used).
    let mut clip_holder: Option<Clipboard> = None;

    loop {
        if shutdown_requested() {
            break;
        }
        term_guard.terminal_mut().draw(|f| ui::ui(f, &app))?;

        if event::poll(Duration::from_millis(50))? {
            if let Event::Key(k) = event::read()? {
                if k.kind == KeyEventKind::Release {
                    continue;
                }
                match handle_key(&mut app, k.code, k.modifiers) {
                    WizardAction::None => {}
                    WizardAction::Copy => actions::do_copy(&mut app, &mut clip_holder),
                    WizardAction::Launch => actions::do_launch(&mut app),
                    WizardAction::SaveTheme(idx) => theme::save_theme_idx(idx),
                    WizardAction::RefreshChecks => {
                        app.checks = checks::run_checks(&app.base_config);
                        app.refresh_installed_models();
                    }
                    WizardAction::SaveConfig => actions::do_save_config(&mut app),
                }
            }
        }

        if app.quit {
            break;
        }
    }

    term_guard.restore()
}
