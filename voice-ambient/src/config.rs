use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::text;
use crate::whisper_infer::model::{validate_language, validate_model_name};

const MAX_CONFIG_FILE_BYTES: u64 = 16 * 1024;
pub const MIN_SILENCE_MS: u64 = 300;
pub const MAX_SILENCE_MS: u64 = 10_000;
pub const DEFAULT_SILENCE_MS: u64 = 1_500;

static CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persistent user defaults stored at `~/.config/voice-input/config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserConfig {
    pub mode: Option<String>,
    pub model: Option<String>,
    pub model_path: Option<String>,
    pub language: Option<String>,
    pub db: Option<String>,
    pub auto_stop: Option<bool>,
    pub silence_ms: Option<u64>,
    pub submit: Option<bool>,
    pub no_save: Option<bool>,
}

pub fn config_file_path() -> Option<PathBuf> {
    text::home_dir().map(|h| h.join(".config/voice-input/config.toml"))
}

fn unquote_toml_string(raw: &str) -> Option<String> {
    let s = raw.trim();
    if let Some(inner) = s.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next()? {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    if let Some(inner) = s.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return Some(inner.to_string());
    }
    if !s.is_empty() && !s.contains(char::is_whitespace) {
        return Some(s.to_string());
    }
    None
}

fn quote_toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn strip_inline_comment(val: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, c) in val.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => return val[..idx].trim(),
            _ => {}
        }
    }
    val.trim()
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Parses a flat TOML config string, validating every known field and silently
/// ignoring invalid values or unknown keys so a broken config never bricks CLI startup.
pub fn parse_config(src: &str) -> UserConfig {
    let mut cfg = UserConfig::default();
    let mut in_table = false;

    for raw_line in src.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_table = true;
            continue;
        }
        if in_table {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = strip_inline_comment(v);
        match key {
            "mode" => {
                if let Some(m) = unquote_toml_string(val) {
                    if matches!(m.as_str(), "type" | "print" | "clip" | "ambient") {
                        cfg.mode = Some(m);
                    }
                }
            }
            "model" => {
                if let Some(m) = unquote_toml_string(val) {
                    if validate_model_name(&m).is_ok() {
                        cfg.model = Some(m);
                    }
                }
            }
            "model_path" => {
                if let Some(p) = unquote_toml_string(val) {
                    if !p.trim().is_empty() && !p.chars().any(|c| c.is_control()) {
                        cfg.model_path = Some(p);
                    }
                }
            }
            "language" => {
                if let Some(lang) = unquote_toml_string(val) {
                    if validate_language(&lang).is_ok() {
                        cfg.language = Some(lang);
                    }
                }
            }
            "db" => {
                if let Some(p) = unquote_toml_string(val) {
                    if !p.trim().is_empty() && !p.chars().any(|c| c.is_control()) {
                        cfg.db = Some(p);
                    }
                }
            }
            "auto_stop" => {
                if let Some(b) = parse_bool(val) {
                    cfg.auto_stop = Some(b);
                }
            }
            "silence_ms" => {
                if let Ok(ms) = val.trim().parse::<u64>() {
                    if (MIN_SILENCE_MS..=MAX_SILENCE_MS).contains(&ms) {
                        cfg.silence_ms = Some(ms);
                    }
                }
            }
            "submit" => {
                if let Some(b) = parse_bool(val) {
                    cfg.submit = Some(b);
                }
            }
            "no_save" => {
                if let Some(b) = parse_bool(val) {
                    cfg.no_save = Some(b);
                }
            }
            _ => {}
        }
    }

    cfg
}

/// Serializes `cfg` to clean TOML.
pub fn serialize_config(cfg: &UserConfig) -> String {
    let mut out = String::from("# voice-input persistent defaults\n");
    if let Some(ref mode) = cfg.mode {
        out.push_str(&format!("mode = {}\n", quote_toml_string(mode)));
    }
    if let Some(ref model) = cfg.model {
        out.push_str(&format!("model = {}\n", quote_toml_string(model)));
    }
    if let Some(ref mp) = cfg.model_path {
        if !mp.trim().is_empty() {
            out.push_str(&format!("model_path = {}\n", quote_toml_string(mp)));
        }
    }
    if let Some(ref lang) = cfg.language {
        out.push_str(&format!("language = {}\n", quote_toml_string(lang)));
    }
    if let Some(ref db) = cfg.db {
        if !db.trim().is_empty() {
            out.push_str(&format!("db = {}\n", quote_toml_string(db)));
        }
    }
    if let Some(v) = cfg.auto_stop {
        out.push_str(&format!("auto_stop = {v}\n"));
    }
    if let Some(ms) = cfg.silence_ms {
        out.push_str(&format!("silence_ms = {ms}\n"));
    }
    if let Some(v) = cfg.submit {
        out.push_str(&format!("submit = {v}\n"));
    }
    if let Some(v) = cfg.no_save {
        out.push_str(&format!("no_save = {v}\n"));
    }
    out
}

/// Loads `UserConfig` from an explicit path, rejecting non-regular files / FIFOs
/// and capping reads to [`MAX_CONFIG_FILE_BYTES`].
pub fn load_config_from_path(path: &Path) -> UserConfig {
    let Ok(meta) = std::fs::metadata(path) else {
        return UserConfig::default();
    };
    if !meta.is_file() {
        return UserConfig::default();
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    else {
        return UserConfig::default();
    };
    let Ok(fd_meta) = file.metadata() else {
        return UserConfig::default();
    };
    if !fd_meta.is_file() {
        return UserConfig::default();
    }
    let mut buf = Vec::new();
    if file.take(MAX_CONFIG_FILE_BYTES).read_to_end(&mut buf).is_err() {
        return UserConfig::default();
    }
    parse_config(&String::from_utf8_lossy(&buf))
}

pub fn load_config() -> UserConfig {
    config_file_path()
        .map(|p| load_config_from_path(&p))
        .unwrap_or_default()
}

/// Atomically persists `cfg` to `path` via a `0o600` `O_EXCL | O_NOFOLLOW` temp file + rename.
pub fn save_config_to_path(path: &Path, cfg: &UserConfig) -> std::io::Result<()> {
    let Some(dir) = path.parent() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "config path has no parent directory",
        ));
    };
    std::fs::create_dir_all(dir)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.toml");
    let seq = CONFIG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let content = serialize_config(cfg);
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp_path)?;
        f.write_all(content.as_bytes())?;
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

pub fn save_config(cfg: &UserConfig) -> Result<PathBuf, String> {
    let path = config_file_path().ok_or_else(|| "HOME is not set".to_string())?;
    save_config_to_path(&path, cfg).map_err(|e| format!("failed to save config: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn parse_and_serialize_roundtrip_and_rejects_invalid_fields() {
        let cfg = UserConfig {
            mode: Some("ambient".to_string()),
            model: Some("small".to_string()),
            model_path: Some("/opt/my \"quoted\"\\model.bin".to_string()),
            language: Some("auto".to_string()),
            db: Some("/home/alice/sessions.db".to_string()),
            auto_stop: Some(true),
            silence_ms: Some(1200),
            submit: Some(false),
            no_save: Some(true),
        };
        let toml = serialize_config(&cfg);
        assert_eq!(parse_config(&toml), cfg);

        // Hostile / invalid values, control chars, duplicate bad bools, and [section] keys are ignored
        let hostile = "
# comment
mode = \"bogus\"
model = \"../etc/passwd\"
model_path = \"/tmp/\x1b[31mbad.bin\"
language = \"en;rm -rf /\"
silence_ms = 50
auto_stop = true
auto_stop = maybe
db = \"/tmp/ok.db\" # trailing comment
[other_section]
model = \"tiny\"
db = \"/tmp/section.db\"
";
        let parsed = parse_config(hostile);
        assert_eq!(parsed.mode, None);
        assert_eq!(parsed.model, None);
        assert_eq!(parsed.model_path, None);
        assert_eq!(parsed.language, None);
        assert_eq!(parsed.silence_ms, None);
        assert_eq!(parsed.auto_stop, Some(true));
        assert_eq!(parsed.db.as_deref(), Some("/tmp/ok.db"));
    }

    #[test]
    fn load_and_save_config_atomic_and_rejects_fifo() {
        let dir = std::env::temp_dir().join(format!(
            "voice-ambient-cfg-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let path = dir.join("nested/config.toml");
        let cfg = UserConfig {
            mode: Some("type".to_string()),
            model: Some("medium".to_string()),
            language: Some("en".to_string()),
            auto_stop: Some(true),
            silence_ms: Some(1800),
            ..UserConfig::default()
        };
        save_config_to_path(&path, &cfg).unwrap();
        assert_eq!(load_config_from_path(&path), cfg);

        // FIFO must not hang and must return default
        let fifo = dir.join("cfg.fifo");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(load_config_from_path(&fifo), UserConfig::default());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
