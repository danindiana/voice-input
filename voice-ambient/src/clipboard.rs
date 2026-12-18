use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use arboard::Clipboard;

use crate::process;

const CLIP_HELPER_TIMEOUT: Duration = Duration::from_secs(2);

/// Outcome of [`copy_text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyBackend {
    /// Copied via a persistent system utility (`wl-copy`/`xclip`/`xsel`) that
    /// survives process exit.
    PersistentHelper,
    /// Copied via `arboard::Clipboard` (on X11, persists while the handle or a
    /// desktop clipboard manager stays alive).
    InProcessArboard,
}

/// Tries to hand `text` off to a native persistent clipboard utility
/// (`wl-copy` on Wayland, `xclip`/`xsel` on X11) resolved strictly from `PATH`.
///
/// Writes stdin on a background thread bounded by [`CLIP_HELPER_TIMEOUT`] so a
/// stalled helper can never deadlock large payloads (>64 KiB pipe buffer), and
/// detaches stdout/stderr so `xclip`'s forked daemon exits cleanly.
fn try_external_clipboard(program: &str, args: &[&str], text: &str) -> bool {
    let Some(bin) = process::find_in_path(program) else {
        return false;
    };
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Place helper in its own process group so timeout cleanup kills stuck children.
    // SAFETY: `setpgid(0, 0)` is async-signal-safe under POSIX.
    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::setpgid(0, 0);
            Ok(())
        });
    }

    let Ok(mut child) = cmd.spawn() else {
        return false;
    };

    let bytes = text.as_bytes().to_vec();
    let (write_tx, write_rx) = mpsc::sync_channel::<bool>(1);
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let ok = stdin.write_all(&bytes).is_ok();
            drop(stdin); // send EOF so xclip/xsel/wl-copy can fork and exit
            let _ = write_tx.send(ok);
        });
    } else {
        let _ = write_tx.send(false);
    }

    let deadline = Instant::now().checked_add(CLIP_HELPER_TIMEOUT);
    let mut write_done = false;
    let mut write_ok = false;

    loop {
        if !write_done {
            match write_rx.try_recv() {
                Ok(ok) => {
                    write_done = true;
                    write_ok = ok;
                    if !ok {
                        process::kill_and_reap_bounded(&mut child);
                        return false;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    process::kill_and_reap_bounded(&mut child);
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        match child.try_wait() {
            Ok(Some(status)) => {
                if !write_done {
                    let rem = deadline
                        .map(|dl| dl.saturating_duration_since(Instant::now()))
                        .unwrap_or(Duration::from_millis(50));
                    write_ok = write_rx.recv_timeout(rem).unwrap_or(false);
                }
                return write_ok && status.success();
            }
            Ok(None) => {
                if let Some(dl) = deadline {
                    if Instant::now() >= dl {
                        process::kill_and_reap_bounded(&mut child);
                        return false;
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                process::kill_and_reap_bounded(&mut child);
                return false;
            }
        }
    }
}

/// Attempts persistent clipboard copy via system utilities (`wl-copy` on Wayland,
/// `xclip`/`xsel` on X11). Returns `true` if a persistent helper succeeded.
pub fn try_persistent_clipboard(text: &str) -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        && try_external_clipboard("wl-copy", &[], text)
    {
        return true;
    }
    if std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
        if try_external_clipboard("xclip", &["-selection", "clipboard", "-in"], text) {
            return true;
        }
        if try_external_clipboard("xsel", &["--clipboard", "--input"], text) {
            return true;
        }
    }
    false
}

/// Copies `text` to the system clipboard.
///
/// Prefers a persistent Linux helper (`wl-copy`/`xclip`/`xsel`) so the text
/// remains available after short-lived CLI processes exit; falls back to
/// `arboard::Clipboard` (storing the handle in `holder` if supplied so X11
/// selection ownership stays alive for interactive TUIs).
pub fn copy_text(
    text: &str,
    holder: Option<&mut Option<Clipboard>>,
) -> Result<CopyBackend, String> {
    if try_persistent_clipboard(text) {
        return Ok(CopyBackend::PersistentHelper);
    }
    let mut cb = Clipboard::new().map_err(|e| format!("clipboard init failed: {e}"))?;
    cb.set_text(text)
        .map_err(|e| format!("clipboard write failed: {e}"))?;
    if let Some(slot) = holder {
        *slot = Some(cb);
    }
    Ok(CopyBackend::InProcessArboard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_external_clipboard_helper_returns_false() {
        assert!(!try_external_clipboard(
            "definitely-nonexistent-clip-helper-xyz",
            &[],
            "hello"
        ));
    }

    #[test]
    fn stalled_helper_with_large_payload_times_out_without_deadlock() {
        // `sleep 10` never reads stdin; a 256 KiB payload exceeds Linux's 64 KiB
        // pipe buffer and would deadlock if write_all ran synchronously.
        let large = "A".repeat(256 * 1024);
        let start = Instant::now();
        let ok = try_external_clipboard("sleep", &["10"], &large);
        assert!(!ok);
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "clipboard helper deadlocked past timeout"
        );
    }
}
