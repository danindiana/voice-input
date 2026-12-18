use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ratatui::style::Color;

use crate::text;

/// Maximum bytes read from the persisted theme file (longest theme name is < 16 bytes).
const MAX_THEME_FILE_BYTES: u64 = 64;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Copy, Clone, Debug)]
pub struct Theme {
    pub name: &'static str,
    pub primary: Color,   // borders, titles, active breadcrumb
    pub secondary: Color, // command preview, accent text, stats
    pub success: Color,   // pass indicators, positive states
    pub text: Color,      // primary body text
    pub dim: Color,       // hints, timestamps, inactive text
    pub warn: Color,      // warning glyphs
    pub err: Color,       // error/fail glyphs
    pub rec_on: Color,    // REC blink "on" state in ambient TUI
    pub hi_fg: Color,     // selected-row foreground
    pub hi_bg: Color,     // selected-row background
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "Cyan",
        primary: Color::Cyan,
        secondary: Color::Yellow,
        success: Color::Green,
        text: Color::White,
        dim: Color::DarkGray,
        warn: Color::Yellow,
        err: Color::Red,
        rec_on: Color::Red,
        hi_fg: Color::Black,
        hi_bg: Color::Cyan,
    },
    Theme {
        name: "Amber",
        primary: Color::Yellow,
        secondary: Color::LightYellow,
        success: Color::LightGreen,
        text: Color::White,
        dim: Color::DarkGray,
        warn: Color::Yellow,
        err: Color::LightRed,
        rec_on: Color::LightRed,
        hi_fg: Color::Black,
        hi_bg: Color::Yellow,
    },
    Theme {
        name: "Phosphor",
        primary: Color::Green,
        secondary: Color::LightGreen,
        success: Color::Green,
        text: Color::LightGreen,
        dim: Color::DarkGray,
        warn: Color::LightYellow,
        err: Color::LightRed,
        rec_on: Color::LightGreen,
        hi_fg: Color::Black,
        hi_bg: Color::Green,
    },
    Theme {
        name: "Neon",
        primary: Color::LightMagenta,
        secondary: Color::LightCyan,
        success: Color::LightGreen,
        text: Color::White,
        dim: Color::DarkGray,
        warn: Color::LightYellow,
        err: Color::LightRed,
        rec_on: Color::LightMagenta,
        hi_fg: Color::Black,
        hi_bg: Color::Magenta,
    },
    Theme {
        name: "Ocean",
        primary: Color::LightBlue,
        secondary: Color::Cyan,
        success: Color::LightGreen,
        text: Color::White,
        dim: Color::DarkGray,
        warn: Color::LightYellow,
        err: Color::LightRed,
        rec_on: Color::LightBlue,
        hi_fg: Color::White,
        hi_bg: Color::Blue,
    },
];

fn theme_file_path() -> Option<PathBuf> {
    text::home_dir().map(|h| h.join(".config/voice-input/theme"))
}

/// Returns the theme at `idx`, wrapping cleanly so indexing can never panic.
pub fn theme_at(idx: usize) -> &'static Theme {
    &THEMES[idx % THEMES.len()]
}

/// Resolves a theme name (trimmed) to its index in `THEMES`, defaulting to `0`.
pub fn parse_theme_idx(name: &str) -> usize {
    let trimmed = name.trim();
    THEMES.iter().position(|t| t.name == trimmed).unwrap_or(0)
}

/// Loads the theme index from an explicit file path, rejecting non-regular files
/// (such as FIFOs or directories), opening non-blocking, and capping the read to
/// [`MAX_THEME_FILE_BYTES`] to prevent hangs or OOM on corrupted/special files.
pub fn load_theme_idx_from_path(path: &Path) -> usize {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if !meta.is_file() {
        return 0;
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    else {
        return 0;
    };
    // Re-check fstat on the opened fd to close any TOCTOU window with a FIFO.
    let Ok(fd_meta) = file.metadata() else {
        return 0;
    };
    if !fd_meta.is_file() {
        return 0;
    }
    let mut buf = Vec::new();
    if file.take(MAX_THEME_FILE_BYTES).read_to_end(&mut buf).is_err() {
        return 0;
    }
    let name = String::from_utf8_lossy(&buf);
    parse_theme_idx(&name)
}

pub fn load_theme_idx() -> usize {
    let Some(path) = theme_file_path() else {
        return 0;
    };
    load_theme_idx_from_path(&path)
}

/// Atomically persists the theme name to `path` via a sibling temp file + rename
/// (mode `0o600`, `O_NOFOLLOW`), preventing torn reads and symlink overwrite attacks.
pub fn save_theme_idx_to_path(path: &Path, idx: usize) -> std::io::Result<()> {
    let Some(dir) = path.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "theme path has no parent directory",
        ));
    };
    std::fs::create_dir_all(dir)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("theme");
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp_path)?;
        f.write_all(theme_at(idx).name.as_bytes())?;
        f.flush()
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

pub fn save_theme_idx(idx: usize) {
    let Some(path) = theme_file_path() else {
        return;
    };
    let _ = save_theme_idx_to_path(&path, idx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn parse_theme_idx_matches_all_and_defaults() {
        for (i, t) in THEMES.iter().enumerate() {
            assert_eq!(parse_theme_idx(t.name), i);
            assert_eq!(parse_theme_idx(&format!("  {}\n", t.name)), i);
        }
        assert_eq!(parse_theme_idx("Unknown"), 0);
        assert_eq!(parse_theme_idx(""), 0);
    }

    #[test]
    fn theme_at_wraps_safely() {
        assert_eq!(theme_at(0).name, "Cyan");
        assert_eq!(theme_at(THEMES.len()).name, "Cyan");
        assert_eq!(theme_at(THEMES.len() + 2).name, THEMES[2].name);
    }

    #[test]
    fn load_and_save_theme_idx_caps_reads_rejects_fifo_and_writes_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "voice-ambient-theme-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Missing file defaults to 0
        assert_eq!(load_theme_idx_from_path(&dir.join("missing")), 0);

        // Directory defaults to 0
        assert_eq!(load_theme_idx_from_path(&dir), 0);

        // Atomic save + round-trip load
        let saved = dir.join("nested/theme");
        save_theme_idx_to_path(&saved, 3).unwrap();
        assert_eq!(load_theme_idx_from_path(&saved), 3);

        // Oversized garbage file (1 MiB) is safely capped and returns 0
        let huge = dir.join("huge");
        std::fs::write(&huge, vec![b'A'; 1024 * 1024]).unwrap();
        assert_eq!(load_theme_idx_from_path(&huge), 0);

        // FIFO must not block and must return 0
        let fifo = dir.join("theme.fifo");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        let rc = unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "mkfifo failed");
        assert_eq!(load_theme_idx_from_path(&fifo), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
