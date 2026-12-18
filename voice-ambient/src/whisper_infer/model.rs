use std::path::{Path, PathBuf};

use crate::text;

const MAX_MODEL_NAME_LEN: usize = 128;

/// Minimum free VRAM (MiB) required for unknown/large models.
/// `large-v3` needs ~3.1 GB weights + ~700 MB runtime buffers ≈ 3800 MiB.
pub const MIN_VRAM_MB: u64 = 3_800;

/// Ordered fallback chain: when VRAM is insufficient for the requested model,
/// try these smaller models in sequence before giving up and using CPU.
pub const FALLBACK_CHAIN: &[&str] = &["large-v3", "medium", "small", "base", "tiny"];

/// Validates a Whisper language code (`"auto"` or 2–3 lowercase ASCII letters,
/// e.g. `"en"`, `"es"`, `"fr"`, `"de"`, `"ja"`, `"zh"`).
pub fn validate_language(lang: &str) -> Result<&str, String> {
    if lang == "auto" {
        return Ok(lang);
    }
    if (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase()) {
        return Ok(lang);
    }
    Err(format!(
        "invalid language '{}': expected 'auto' or a 2–3 letter lowercase code (e.g. en, es, fr, ja)",
        text::sanitize_single_line(lang)
    ))
}

/// Returns the file size in bytes if `model_name` is installed on disk under
/// `~/.cache/whisper/ggml-<model>.bin` as a regular file.
pub fn installed_model_size(model_name: &str) -> Option<u64> {
    let valid = validate_model_name(model_name).ok()?;
    let path = default_model_path(valid);
    let meta = std::fs::metadata(&path).ok()?;
    meta.is_file().then_some(meta.len())
}

/// Formats a byte count cleanly for UI badges (e.g. `"2.9 GB"`, `"466 MB"`).
pub fn format_bytes_human(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.0} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Validates a Whisper model identifier (e.g. `"large-v3"`, `"medium.en"`).
/// Uses a strict allowlist: 1..=128 ASCII chars starting with `[A-Za-z0-9]`,
/// containing only `[A-Za-z0-9._-]`, and never containing `..`.
pub fn validate_model_name(model_name: &str) -> Result<&str, String> {
    if model_name.is_empty() {
        return Err("model name must not be empty".to_string());
    }
    if model_name.len() > MAX_MODEL_NAME_LEN {
        return Err(format!(
            "invalid model name: exceeds maximum length of {} bytes",
            MAX_MODEL_NAME_LEN
        ));
    }
    let first = model_name.as_bytes()[0];
    if !first.is_ascii_alphanumeric() {
        return Err(format!(
            "invalid model name '{}': must start with an ASCII letter or digit",
            text::sanitize_single_line(model_name)
        ));
    }
    if model_name.contains("..")
        || !model_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(format!(
            "invalid model name '{}': only [A-Za-z0-9._-] without '..' are allowed",
            text::sanitize_single_line(model_name)
        ));
    }
    Ok(model_name)
}

/// Validates an explicit GGML model file path before attempting GPU queries or
/// passing it to native `whisper.cpp`.
pub fn validate_model_path(model_path: &str) -> Result<&Path, String> {
    if model_path.trim().is_empty() {
        return Err("whisper model path is empty".to_string());
    }
    if model_path.contains('\0') {
        return Err("whisper model path must not contain NUL bytes".to_string());
    }
    let path = Path::new(model_path);
    if !path.is_file() {
        return Err(format!(
            "whisper model file not found or not a regular file: '{}'",
            text::sanitize_single_line(model_path)
        ));
    }
    Ok(path)
}

/// Construct the default GGML model path from a model name.
/// `"large-v3"` → `~/.cache/whisper/ggml-large-v3.bin`
pub fn default_model_path(model_name: &str) -> PathBuf {
    let filename = format!("ggml-{}.bin", model_name);
    match text::home_dir() {
        Some(home) => home.join(".cache/whisper").join(filename),
        None => PathBuf::from(".cache/whisper").join(filename),
    }
}

/// Validates `model_name` and constructs its default GGML model path.
pub fn try_default_model_path(model_name: &str) -> Result<PathBuf, String> {
    let valid = validate_model_name(model_name)?;
    Ok(default_model_path(valid))
}

/// Approximate minimum free VRAM (MiB) required per model family.
/// Handles `.en` suffixes, quantized tags (`-q5_0`, `-q8_0`), and `large-v3-turbo`.
pub fn vram_for_model(name: &str) -> u64 {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("tiny") {
        200
    } else if lower.starts_with("base") {
        350
    } else if lower.starts_with("small") {
        700
    } else if lower.starts_with("medium") {
        2_000
    } else if lower.starts_with("large-v3-turbo") || lower.starts_with("turbo") {
        2_100
    } else if lower.starts_with("large") {
        3_800
    } else {
        MIN_VRAM_MB
    }
}

/// Estimates minimum free VRAM (MiB) for an arbitrary GGML file on disk by
/// combining the file's size (weights) with runtime buffer headroom (~25% + 200 MiB).
/// Falls back to [`MIN_VRAM_MB`] if metadata cannot be read or file is empty.
pub fn estimate_vram_for_path(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return MIN_VRAM_MB;
    };
    let bytes = meta.len();
    if bytes == 0 {
        return MIN_VRAM_MB;
    }
    let file_mib = bytes.div_ceil(1024 * 1024);
    let headroom = (file_mib / 4).max(200);
    file_mib.saturating_add(headroom)
}

/// Builds the ordered fallback chain starting from `model_name`.
pub fn fallback_chain_from(model_name: &str) -> Vec<&str> {
    if let Some(start) = FALLBACK_CHAIN.iter().position(|&n| n == model_name) {
        FALLBACK_CHAIN[start..].to_vec()
    } else {
        // Requested model is not in the standard chain (e.g., "large-v2" or "medium.en"):
        // try the requested model first, then step through the fallback chain.
        let mut chain = Vec::with_capacity(FALLBACK_CHAIN.len() + 1);
        chain.push(model_name);
        chain.extend_from_slice(FALLBACK_CHAIN);
        chain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_model_name_accepts_valid_and_rejects_traversal() {
        assert_eq!(validate_model_name("large-v3"), Ok("large-v3"));
        assert_eq!(validate_model_name("medium.en"), Ok("medium.en"));
        assert_eq!(
            validate_model_name("large-v3-turbo-q5_0"),
            Ok("large-v3-turbo-q5_0")
        );
        assert_eq!(validate_model_name("base"), Ok("base"));

        assert!(validate_model_name("").is_err());
        assert!(validate_model_name(".").is_err());
        assert!(validate_model_name("..").is_err());
        assert!(validate_model_name(".hidden").is_err());
        assert!(validate_model_name("-rf").is_err());
        assert!(validate_model_name("--help").is_err());
        assert!(validate_model_name("foo bar").is_err());
        assert!(validate_model_name("foo\nbar").is_err());
        assert!(validate_model_name("foo;rm").is_err());
        assert!(validate_model_name("../etc/passwd").is_err());
        assert!(validate_model_name("foo/bar").is_err());
        assert!(validate_model_name("foo\\bar").is_err());
        assert!(validate_model_name("bad..name").is_err());
        assert!(validate_model_name("bad\0name").is_err());
        assert!(validate_model_name(&"a".repeat(MAX_MODEL_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn validate_model_path_rejects_empty_nul_dir_and_missing() {
        assert!(validate_model_path("").is_err());
        assert!(validate_model_path("   ").is_err());
        assert!(validate_model_path("/tmp/foo\0bar.bin").is_err());
        assert!(validate_model_path("/tmp").is_err());
        assert!(validate_model_path("/nonexistent/ggml-missing.bin").is_err());

        let tmp = std::env::temp_dir().join(format!(
            "voice-ambient-model-test-{}.bin",
            std::process::id()
        ));
        std::fs::write(&tmp, b"dummy").unwrap();
        assert!(validate_model_path(&tmp.to_string_lossy()).is_ok());
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn default_model_path_uses_expected_filename() {
        let p = default_model_path("medium");
        assert!(p.ends_with(".cache/whisper/ggml-medium.bin"));
    }

    #[test]
    fn vram_and_fallback_chain_lookup() {
        assert_eq!(vram_for_model("large-v3"), 3_800);
        assert_eq!(vram_for_model("large-v3-turbo"), 2_100);
        assert_eq!(vram_for_model("medium"), 2_000);
        assert_eq!(vram_for_model("medium.en"), 2_000);
        assert_eq!(vram_for_model("small.en"), 700);
        assert_eq!(vram_for_model("small-q5_1"), 700);
        assert_eq!(vram_for_model("base.en"), 350);
        assert_eq!(vram_for_model("tiny"), 200);
        assert_eq!(vram_for_model("tiny.en"), 200);
        assert_eq!(vram_for_model("custom-model"), MIN_VRAM_MB);

        assert_eq!(
            fallback_chain_from("large-v3"),
            vec!["large-v3", "medium", "small", "base", "tiny"]
        );
        assert_eq!(
            fallback_chain_from("medium"),
            vec!["medium", "small", "base", "tiny"]
        );
        assert_eq!(fallback_chain_from("tiny"), vec!["tiny"]);
        assert_eq!(
            fallback_chain_from("large-v2"),
            vec!["large-v2", "large-v3", "medium", "small", "base", "tiny"]
        );
    }

    #[test]
    fn estimate_vram_for_path_uses_file_size_and_headroom() {
        let tmp = std::env::temp_dir().join(format!(
            "voice-ambient-vram-est-{}.bin",
            std::process::id()
        ));
        // 4 MiB file -> 4 + max(1, 200) = 204 MiB
        std::fs::write(&tmp, vec![0u8; 4 * 1024 * 1024]).unwrap();
        assert_eq!(estimate_vram_for_path(&tmp), 204);
        let _ = std::fs::remove_file(&tmp);

        // Missing path falls back to MIN_VRAM_MB
        assert_eq!(
            estimate_vram_for_path(Path::new("/nonexistent/model.bin")),
            MIN_VRAM_MB
        );
    }

    #[test]
    fn validate_language_and_format_bytes() {
        assert_eq!(validate_language("en"), Ok("en"));
        assert_eq!(validate_language("auto"), Ok("auto"));
        assert_eq!(validate_language("ja"), Ok("ja"));
        assert_eq!(validate_language("yue"), Ok("yue"));

        assert!(validate_language("").is_err());
        assert!(validate_language("EN").is_err());
        assert!(validate_language("english").is_err());
        assert!(validate_language("en;rm").is_err());
        assert!(validate_language("../").is_err());

        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(487_601_967), "465 MB");
        assert_eq!(format_bytes_human(3_095_033_483), "2.9 GB");
    }
}
