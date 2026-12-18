use std::io::{self, Stdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

use crossterm::{
    cursor, execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static SIGNAL_HANDLER_INIT: Once = Once::new();

/// Async-signal-safe handler for `SIGINT`, `SIGTERM`, and `SIGHUP`.
/// Only stores to a lock-free `AtomicBool`; the TUI event loop polls it every
/// tick and exits cleanly through [`TerminalGuard::restore`].
extern "C" fn handle_shutdown_signal(_sig: libc::c_int) {
    SHUTDOWN_REQUESTED.store(true, Ordering::Relaxed);
}

/// Registers async-signal-safe handlers for `SIGINT`, `SIGTERM`, and `SIGHUP`
/// (idempotent) and returns a reference to the shutdown flag.
pub fn install_shutdown_signal_handler() -> &'static AtomicBool {
    SHUTDOWN_REQUESTED.store(false, Ordering::Relaxed);
    SIGNAL_HANDLER_INIT.call_once(|| {
        // SAFETY: `sigaction` with a pure `extern "C"` handler that only writes
        // a lock-free `AtomicBool` is async-signal-safe under POSIX.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = handle_shutdown_signal as *const () as usize;
            libc::sigemptyset(&mut sa.sa_mask);
            sa.sa_flags = 0;
            for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
                libc::sigaction(sig, &sa, std::ptr::null_mut());
            }
        }
    });
    &SHUTDOWN_REQUESTED
}

/// Returns `true` if `SIGINT`, `SIGTERM`, or `SIGHUP` has been received.
pub fn shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::Relaxed)
}

/// Restores the terminal from raw mode and alternate screen, best-effort.
/// Safe to invoke from panic hooks, drop guards, or pre-`exec` cleanup.
pub fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, cursor::Show);
}

/// RAII wrapper around a Ratatui `Terminal<CrosstermBackend<Stdout>>` that
/// enters raw mode + alternate screen on construction and unconditionally
/// restores the terminal when dropped (including on `?` early returns and panics).
pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    restored: bool,
}

impl TerminalGuard {
    /// Enters raw mode, switches to the alternate screen, and builds a Ratatui
    /// terminal. If entering the alternate screen or creating the terminal fails,
    /// raw mode is disabled before returning the error.
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        if let Err(e) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(e);
        }
        match Terminal::new(CrosstermBackend::new(stdout)) {
            Ok(terminal) => Ok(Self {
                terminal,
                restored: false,
            }),
            Err(e) => {
                restore_terminal();
                Err(e)
            }
        }
    }

    pub fn terminal_mut(&mut self) -> &mut Terminal<CrosstermBackend<Stdout>> {
        &mut self.terminal
    }

    /// Explicitly restores the terminal (e.g. before `exec()` or joining
    /// background threads). Subsequent drops become a no-op.
    pub fn restore(&mut self) -> io::Result<()> {
        if self.restored {
            return Ok(());
        }
        self.restored = true;
        let r1 = disable_raw_mode();
        let r2 = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let r3 = self.terminal.show_cursor();
        r1.and(r2).and(r3)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.restore();
        }
    }
}
