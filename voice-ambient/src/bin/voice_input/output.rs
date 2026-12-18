use std::process::Command;
use std::time::Duration;

use enigo::{Enigo, Key, Keyboard, Settings};
use voice_ambient::clipboard::{self, CopyBackend};
use voice_ambient::{process, text};

use crate::Mode;

const WAYLAND_TYPE_TIMEOUT: Duration = Duration::from_secs(10);

/// Prepares raw Whisper transcription text according to the chosen output mode.
pub(crate) fn prepare_transcript(mode: Mode, raw_text: &str) -> String {
    match mode {
        Mode::Type => text::sanitize_for_typing(raw_text),
        Mode::Print | Mode::Clip => text::strip_nul(raw_text).trim().to_string(),
        Mode::Ambient => String::new(),
    }
}

fn is_wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn build_wtype_text_args(content: &str) -> Vec<String> {
    vec!["--".to_string(), content.to_string()]
}

fn build_ydotool_text_args(content: &str) -> Vec<String> {
    vec!["type".to_string(), "--".to_string(), content.to_string()]
}

/// Attempts native Wayland typing via `wtype` or `ydotool` (resolved strictly
/// from `PATH` with a hard timeout). Returns `true` if typing succeeded.
fn try_wayland_type(content: &str, submit: bool) -> bool {
    if let Some(wtype) = process::find_in_path("wtype") {
        let mut cmd = Command::new(&wtype);
        cmd.args(build_wtype_text_args(content));
        let ok = process::run_command_with_timeout(&mut cmd, WAYLAND_TYPE_TIMEOUT)
            .is_some_and(|o| o.status.success());
        if ok {
            if submit {
                let mut ret = Command::new(&wtype);
                ret.args(["-k", "Return"]);
                let _ = process::run_command_with_timeout(&mut ret, WAYLAND_TYPE_TIMEOUT);
            }
            return true;
        }
    }

    if let Some(ydotool) = process::find_in_path("ydotool") {
        let mut cmd = Command::new(&ydotool);
        cmd.args(build_ydotool_text_args(content));
        let ok = process::run_command_with_timeout(&mut cmd, WAYLAND_TYPE_TIMEOUT)
            .is_some_and(|o| o.status.success());
        if ok {
            if submit {
                // Linux input event keycode 28 = KEY_ENTER (press + release).
                let mut ret = Command::new(&ydotool);
                ret.args(["key", "28:1", "28:0"]);
                let _ = process::run_command_with_timeout(&mut ret, WAYLAND_TYPE_TIMEOUT);
            }
            return true;
        }
    }

    false
}

/// Dispatches sanitized transcript text according to `mode`.
pub(crate) fn dispatch_output(mode: Mode, submit: bool, content: &str) -> Result<(), String> {
    match mode {
        Mode::Print => {
            println!("{content}");
            Ok(())
        }
        Mode::Type => {
            let wayland = is_wayland_session();
            if wayland && try_wayland_type(content, submit) {
                return Ok(());
            }

            let mut enigo = Enigo::new(&Settings::default()).map_err(|e| {
                if wayland {
                    format!(
                        "Wayland typing failed (install `wtype` or `ydotool`) and X11 enigo init failed: {e}"
                    )
                } else {
                    format!("enigo init failed: {e}")
                }
            })?;
            enigo
                .text(content)
                .map_err(|e| format!("enigo text failed: {e}"))?;
            if submit {
                enigo
                    .key(Key::Return, enigo::Direction::Click)
                    .map_err(|e| format!("enigo Return failed: {e}"))?;
            }
            Ok(())
        }
        Mode::Clip => {
            let backend = clipboard::copy_text(content, None)?;
            eprintln!(
                "[voice-input] Copied {} chars to clipboard",
                content.chars().count()
            );
            if backend == CopyBackend::InProcessArboard {
                eprintln!(
                    "[voice-input] Warning: xclip/xsel/wl-copy not available; on X11 without a clipboard manager, clipboard contents may clear on exit"
                );
            }
            Ok(())
        }
        Mode::Ambient => Err("ambient mode does not dispatch single-shot output".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_transcript_sanitizes_type_and_strips_nul_elsewhere() {
        assert_eq!(
            prepare_transcript(Mode::Type, "\x1b[31mhello\nworld\x00"),
            "hello world"
        );
        assert_eq!(
            prepare_transcript(Mode::Print, "  hello\0 world  "),
            "hello world"
        );
        assert_eq!(
            prepare_transcript(Mode::Clip, "  hello\0\nworld  "),
            "hello\nworld"
        );
    }

    #[test]
    fn wayland_type_args_guard_leading_hyphens() {
        assert_eq!(build_wtype_text_args("-k Return"), vec!["--", "-k Return"]);
        assert_eq!(
            build_ydotool_text_args("--file /etc/passwd"),
            vec!["type", "--", "--file /etc/passwd"]
        );
    }
}
