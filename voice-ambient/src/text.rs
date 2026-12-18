use std::path::PathBuf;

/// Returns the user's home directory from `HOME`, or `None` if unset or empty.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Validates a SQLite database path argument (shared across binaries).
/// Rejects empty paths, NUL bytes, symlinks, directories, and non-regular files
/// (such as FIFOs that would block `Connection::open()`).
pub fn validate_db_path(path: &str) -> Result<&str, String> {
    if path.trim().is_empty() {
        return Err("database path must not be empty".to_string());
    }
    if path.contains('\0') {
        return Err("database path must not contain NUL bytes".to_string());
    }
    if path != ":memory:" {
        if let Ok(meta) = std::fs::symlink_metadata(path) {
            let safe = sanitize_single_line(path);
            if meta.file_type().is_symlink() {
                return Err(format!("database path '{}' must not be a symlink", safe));
            }
            if meta.is_dir() {
                return Err(format!("database path '{}' is a directory", safe));
            }
            if !meta.file_type().is_file() {
                return Err(format!(
                    "database path '{}' is not a regular file",
                    safe
                ));
            }
        }
    }
    Ok(path)
}

/// Safely truncates a UTF-8 string to at most `max_chars` Unicode scalar values,
/// appending `"…"` when truncation occurs. Never panics on multi-byte characters.
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = s.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match chars.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if chars.next().is_none() {
        return out;
    }
    // Truncation needed: drop last char and replace with ellipsis.
    out.pop();
    out.push('…');
    out
}

/// Extracts `HH:MM:SS` from an ISO-8601 / RFC3339 timestamp string without
/// risking panics on short or non-ASCII inputs. Validates hour/minute/second
/// bounds (`00..=23`, `00..=59`, `00..=60`). Falls back to `ts` unchanged.
pub fn format_timestamp_hms(ts: &str) -> &str {
    if let Some(hms) = ts.get(11..19) {
        let b = hms.as_bytes();
        if b.len() == 8
            && b[0].is_ascii_digit()
            && b[1].is_ascii_digit()
            && b[2] == b':'
            && b[3].is_ascii_digit()
            && b[4].is_ascii_digit()
            && b[5] == b':'
            && b[6].is_ascii_digit()
            && b[7].is_ascii_digit()
        {
            let hh = (b[0] - b'0') * 10 + (b[1] - b'0');
            let mm = (b[3] - b'0') * 10 + (b[4] - b'0');
            let ss = (b[6] - b'0') * 10 + (b[7] - b'0');
            if hh <= 23 && mm <= 59 && ss <= 60 {
                return hms;
            }
        }
    }
    ts
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Consumes an ECMA-48 string-terminated sequence (OSC/DCS/SOS/PM/APC) up to
/// BEL (`\x07`), 7-bit ST (`\x1b\\`), or 8-bit ST (`\u{009C}`).
fn skip_string_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(ch) = chars.next() {
        if ch == '\x07' || ch == '\u{009c}' {
            break;
        }
        if ch == '\x1b' && chars.peek() == Some(&'\\') {
            chars.next();
            break;
        }
    }
}

/// Consumes a CSI sequence up to its final byte (`0x40..=0x7E`).
fn skip_csi_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    for ch in chars.by_ref() {
        if ('@'..='~').contains(&ch) {
            break;
        }
    }
}

/// Strips ANSI CSI/OSC/DCS/SOS/PM/APC escape sequences, Unicode Bidi override
/// characters, and all C0/C1 control characters (including NUL and ESC),
/// replacing whitespace control chars (`\n`, `\r`, `\t`) with spaces.
/// Prevents terminal escape injection, Bidi spoofing, and forged multi-line logs.
pub fn sanitize_single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                // CSI sequence: ESC [ ... <final byte 0x40..=0x7E>
                Some('[') => {
                    chars.next();
                    skip_csi_escape(&mut chars);
                }
                // String-terminated sequences: OSC (]), DCS (P), SOS (X), PM (^), APC (_)
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    chars.next();
                    skip_string_escape(&mut chars);
                }
                // 2-byte ESC sequence (e.g. ESC c, ESC 7, ESC 8)
                Some(next) if (' '..='~').contains(&next) => {
                    chars.next();
                }
                _ => {}
            }
            continue;
        }
        // 8-bit C1 CSI sequence (U+009B)
        if c == '\u{009b}' {
            skip_csi_escape(&mut chars);
            continue;
        }
        // 8-bit C1 DCS/SOS/OSC/PM/APC sequences
        if matches!(c, '\u{0090}' | '\u{0098}' | '\u{009d}' | '\u{009e}' | '\u{009f}') {
            skip_string_escape(&mut chars);
            continue;
        }
        if matches!(c, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if !c.is_control() && !is_bidi_control(c) {
            out.push(c);
        }
    }
    out
}

/// Sanitizes Whisper transcript text before typing into an active window via
/// keyboard automation: removes NUL bytes, ANSI escape sequences, Bidi controls,
/// and control characters (including newlines so `--mode type` without `--submit`
/// cannot execute commands), then trims surrounding whitespace.
pub fn sanitize_for_typing(s: &str) -> String {
    sanitize_single_line(s).trim().to_string()
}

/// Removes NUL bytes (`\0`) that cannot be represented in C strings / X11 APIs.
pub fn strip_nul(s: &str) -> String {
    s.chars().filter(|&c| c != '\0').collect()
}

/// POSIX-quotes a single shell argument when it is empty or contains characters
/// that could be interpreted by a shell (whitespace, quotes, `$`, `;`, etc.).
/// Control characters (e.g. `\n`, `\r`, `\x1b`) use ANSI-C `$'...'` quoting so
/// clipboard pastes remain single-line and safe.
pub fn shell_quote_arg(arg: &str) -> String {
    let clean = strip_nul(arg);
    if clean.is_empty() {
        return "''".to_string();
    }
    if clean.chars().any(|c| c.is_control()) {
        let mut out = String::with_capacity(clean.len() + 4);
        out.push_str("$'");
        for c in clean.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\'' => out.push_str("\\'"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => {
                    for b in c.to_string().as_bytes() {
                        out.push_str(&format!("\\x{:02x}", b));
                    }
                }
                _ => out.push(c),
            }
        }
        out.push('\'');
        return out;
    }
    let is_safe = clean.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'_' | b'.' | b'/' | b':' | b'=' | b'+' | b'-' | b'@' | b',')
    });
    if is_safe {
        clean
    } else {
        format!("'{}'", clean.replace('\'', "'\\''"))
    }
}

/// Formats a program and argument list into a shell-safe display/clipboard string.
pub fn format_shell_command(program: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    let quoted_prog = if program.contains('=') {
        let clean = strip_nul(program);
        if clean.chars().any(|c| c.is_control()) {
            shell_quote_arg(&clean)
        } else {
            format!("'{}'", clean.replace('\'', "'\\''"))
        }
    } else {
        shell_quote_arg(program)
    };
    parts.push(quoted_prog);
    for arg in args {
        parts.push(shell_quote_arg(arg));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_handles_ascii_and_empty() {
        assert_eq!(truncate_chars("", 5), "");
        assert_eq!(truncate_chars("hello", 0), "");
        assert_eq!(truncate_chars("hello", 1), "…");
        assert_eq!(truncate_chars("hello", 5), "hello");
        assert_eq!(truncate_chars("hello", 10), "hello");
        assert_eq!(truncate_chars("hello world", 5), "hell…");
    }

    #[test]
    fn truncate_chars_handles_multibyte_utf8() {
        assert_eq!(truncate_chars("café", 4), "café");
        assert_eq!(truncate_chars("café!", 4), "caf…");
        assert_eq!(truncate_chars("日本語テスト", 4), "日本語…");
        assert_eq!(truncate_chars("🎤🔊📝✅", 3), "🎤🔊…");
        assert_eq!(truncate_chars("🎤🔊", 2), "🎤🔊");
    }

    #[test]
    fn format_timestamp_hms_valid_and_invalid() {
        assert_eq!(
            format_timestamp_hms("2026-05-01T14:32:01.123456+00:00"),
            "14:32:01"
        );
        assert_eq!(format_timestamp_hms("2026-05-01T00:00:00Z"), "00:00:00");
        assert_eq!(format_timestamp_hms("2026-05-01T23:59:60Z"), "23:59:60");
        assert_eq!(format_timestamp_hms("short"), "short");
        // Out-of-range clock digits are rejected as invalid timestamps
        let bogus = "2026-05-01T99:99:99Z";
        assert_eq!(format_timestamp_hms(bogus), bogus);
        // Multi-byte UTF-8 where byte offsets 11..19 would panic if sliced directly
        let utf8 = "🎤日本語テキスト音声認識テスト";
        assert_eq!(format_timestamp_hms(utf8), utf8);
    }

    #[test]
    fn shell_quote_arg_leaves_safe_unquoted_and_escapes_unsafe() {
        assert_eq!(shell_quote_arg("voice-input"), "voice-input");
        assert_eq!(shell_quote_arg("--mode"), "--mode");
        assert_eq!(
            shell_quote_arg("/home/user/.local/share/sessions.db"),
            "/home/user/.local/share/sessions.db"
        );
        assert_eq!(shell_quote_arg(""), "''");
        assert_eq!(
            shell_quote_arg("/home/my user/sessions.db"),
            "'/home/my user/sessions.db'"
        );
        assert_eq!(shell_quote_arg("foo; rm -rf /"), "'foo; rm -rf /'");
        assert_eq!(shell_quote_arg("it's $(bad)"), "'it'\\''s $(bad)'");
    }

    #[test]
    fn format_shell_command_quotes_only_needed_parts() {
        let args = vec![
            "--mode".to_string(),
            "ambient".to_string(),
            "--db".to_string(),
            "/home/a b/sessions.db".to_string(),
        ];
        assert_eq!(
            format_shell_command("voice-input", &args),
            "voice-input --mode ambient --db '/home/a b/sessions.db'"
        );
    }

    #[test]
    fn sanitize_single_line_and_typing_strip_escapes_dcs_bidi_nul_and_controls() {
        // ANSI CSI + OSC + DCS + APC + C1 OSC + Bidi override + NUL + newline + CR + Ctrl-C + BEL
        let hostile = "\x1b[31mhello\x1b[0m\r\n\x1bP1$rpayload\x1b\\world\x1b_apc\x1b\\\u{009d}0;c1osc\u{009c}\u{202e}spoof\x00\x03\x07\x1b]0;title\x07\u{009b}2J\t日本語🎤";
        let clean = sanitize_for_typing(hostile);
        assert_eq!(clean, "hello  worldspoof 日本語🎤");
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\0'));
        assert!(!clean.contains('\n'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\x03'));
        assert!(!clean.contains('\u{202e}'));
        assert!(!clean.contains("payload"));
        assert!(!clean.contains("apc"));
        assert!(!clean.contains("c1osc"));

        assert_eq!(sanitize_for_typing("  -e rm -rf / \n"), "-e rm -rf /");
        assert_eq!(sanitize_for_typing("\0\r\n\x1b[2J\x07"), "");
    }

    #[test]
    fn shell_quote_handles_newlines_nul_and_env_assignment_program() {
        let quoted = shell_quote_arg("/home/a\nrm -rf /\x1b[0m");
        assert!(!quoted.contains('\n'));
        assert!(!quoted.contains('\x1b'));
        assert_eq!(quoted, "$'/home/a\\nrm -rf /\\x1b[0m'");

        assert_eq!(shell_quote_arg("abc\0def"), "abcdef");

        assert_eq!(
            format_shell_command("FOO=bar", &["--flag".to_string()]),
            "'FOO=bar' --flag"
        );
    }
}
