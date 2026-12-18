use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use voice_ambient::{process, text};

use crate::die;

pub(crate) fn push_flag_path(out: &mut Vec<OsString>, flag: &str, value: &Path) {
    if value.as_os_str().as_bytes().starts_with(b"-") {
        let mut combined = OsString::from(flag);
        combined.push("=");
        combined.push(value.as_os_str());
        out.push(combined);
    } else {
        out.push(flag.into());
        out.push(value.as_os_str().to_os_string());
    }
}

pub(crate) fn build_ambient_args(
    model_name: &str,
    model_path: Option<&Path>,
    language: &str,
    db: Option<&Path>,
    no_save: bool,
) -> Vec<OsString> {
    let mut out: Vec<OsString> = vec![
        "--model".into(),
        model_name.into(),
        "--lang".into(),
        language.into(),
    ];
    if let Some(mp) = model_path {
        push_flag_path(&mut out, "--model-path", mp);
    }
    if let Some(db_path) = db {
        push_flag_path(&mut out, "--db", db_path);
    }
    if no_save {
        out.push("--no-save".into());
    } else {
        out.push("--save".into());
    }
    out
}

pub(crate) fn ambient_binary_path(current_exe: &Path) -> PathBuf {
    let bin_dir = current_exe.parent().unwrap_or(current_exe);
    bin_dir.join("voice-ambient")
}

fn validate_db_arg(db: &Path) -> Result<(), String> {
    let Some(s) = db.to_str() else {
        return Err("database path is not valid UTF-8".to_string());
    };
    text::validate_db_path(s).map(|_| ())
}

pub(crate) fn run_ambient(
    model_name: &str,
    model_path: Option<&Path>,
    language: &str,
    db: Option<&Path>,
    no_save: bool,
) -> ! {
    if let Some(db_path) = db {
        if let Err(e) = validate_db_arg(db_path) {
            die(&e);
        }
    }

    // Prefer sibling executable, falling back to searching PATH.
    let ambient_bin = process::find_binary_path("voice-ambient").unwrap_or_else(|| {
        let exe = std::env::current_exe().unwrap_or_default();
        let expected = ambient_binary_path(&exe);
        eprintln!(
            "[voice-input] voice-ambient binary not found at {} or in PATH",
            expected.display()
        );
        eprintln!("[voice-input] Build it with: cargo build --bin voice-ambient --release");
        std::process::exit(1);
    });

    let mut cmd = Command::new(&ambient_bin);
    cmd.args(build_ambient_args(
        model_name, model_path, language, db, no_save,
    ))
    .env("VOICE_WHISPER_MODEL", model_name)
    .env("VOICE_WHISPER_LANG", language);

    let err = cmd.exec();
    die(&format!("exec failed: {err}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_args_omit_model_path_unless_explicit() {
        let ambient_args = build_ambient_args("large-v3", None, "en", None, false);
        assert_eq!(
            ambient_args,
            vec!["--model", "large-v3", "--lang", "en", "--save"]
        );

        let ambient_args = build_ambient_args(
            "large-v3",
            Some(Path::new("/opt/models/custom.bin")),
            "auto",
            None,
            true,
        );
        assert_eq!(
            ambient_args,
            vec![
                "--model",
                "large-v3",
                "--lang",
                "auto",
                "--model-path",
                "/opt/models/custom.bin",
                "--no-save",
            ]
        );
    }

    #[test]
    fn ambient_binary_resolves_sibling() {
        assert_eq!(
            ambient_binary_path(Path::new("/opt/bin/voice-input")),
            PathBuf::from("/opt/bin/voice-ambient")
        );
    }

    #[test]
    fn ambient_args_guard_hyphen_prefixed_paths() {
        let ambient_args = build_ambient_args(
            "large-v3",
            Some(Path::new("-weird.bin")),
            "en",
            Some(Path::new("-weird.db")),
            false,
        );
        assert_eq!(
            ambient_args,
            vec![
                "--model",
                "large-v3",
                "--lang",
                "en",
                "--model-path=-weird.bin",
                "--db=-weird.db",
                "--save",
            ]
        );
    }

    #[test]
    fn validate_db_arg_rejects_empty_and_dir() {
        assert!(validate_db_arg(Path::new("")).is_err());
        assert!(validate_db_arg(Path::new("   ")).is_err());
        assert!(validate_db_arg(Path::new("/tmp")).is_err());
        assert!(validate_db_arg(Path::new(":memory:")).is_ok());
        assert!(validate_db_arg(Path::new("/tmp/sessions.db")).is_ok());
    }
}
