use enigo::{Enigo, Key, Keyboard, Settings};
use voice_ambient::clipboard::{self, CopyBackend};
use voice_ambient::text;

use crate::Mode;

/// Prepares raw Whisper transcription text according to the chosen output mode.
pub(crate) fn prepare_transcript(mode: Mode, raw_text: &str) -> String {
    match mode {
        Mode::Type => text::sanitize_for_typing(raw_text),
        Mode::Print | Mode::Clip => text::strip_nul(raw_text).trim().to_string(),
        Mode::Ambient => String::new(),
    }
}

/// Dispatches sanitized transcript text according to `mode`.
pub(crate) fn dispatch_output(mode: Mode, submit: bool, content: &str) -> Result<(), String> {
    match mode {
        Mode::Print => {
            println!("{content}");
            Ok(())
        }
        Mode::Type => {
            let mut enigo = Enigo::new(&Settings::default())
                .map_err(|e| format!("enigo init failed: {e}"))?;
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
}
