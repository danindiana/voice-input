use std::path::{Path, PathBuf};

use voice_ambient::config::UserConfig;
use voice_ambient::{process, text};

use crate::state::{App, Mode};

/// Structured representation of the command to execute or display.
/// Keeping arguments separate prevents shell-injection bugs when launching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandSpec {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
}

impl CommandSpec {
    /// Renders a shell-safe command string for UI preview and clipboard copy.
    pub(crate) fn to_shell_string(&self) -> String {
        text::format_shell_command(&self.program, &self.args)
    }

    /// Resolves the executable path for direct `exec()` without invoking a shell.
    pub(crate) fn resolved_program(&self) -> Option<PathBuf> {
        process::find_binary_path(&self.program)
    }
}

pub(crate) fn build_command_spec(app: &App, home: Option<&Path>) -> CommandSpec {
    let Some(mode) = app.selected_mode else {
        return CommandSpec {
            program: "voice-input".to_string(),
            args: Vec::new(),
        };
    };

    let mut args = vec!["--mode".to_string(), mode.as_str().to_string()];

    let cfg = &app.base_config;

    if let Some(mp) = app.custom_model_path() {
        if mp.starts_with('-') {
            args.push(format!("--model-path={mp}"));
        } else {
            args.push("--model-path".to_string());
            args.push(mp.to_string());
        }
    } else if app.model() != "large-v3"
        || cfg.model_path.is_some()
        || cfg.model.as_deref().is_some_and(|m| m != app.model())
    {
        args.push("--model".to_string());
        args.push(app.model().to_string());
    }

    if mode == Mode::Type {
        if app.opt_submit {
            args.push("--submit".to_string());
        } else if cfg.submit == Some(true) {
            args.push("--no-submit".to_string());
        }
    }
    if mode != Mode::Ambient {
        if app.opt_auto_stop {
            args.push("--auto-stop".to_string());
        } else if cfg.auto_stop == Some(true) {
            args.push("--no-auto-stop".to_string());
        }
    }
    if app.language() != "en" || cfg.language.as_deref().is_some_and(|l| l != app.language()) {
        args.push("--lang".to_string());
        args.push(app.language().to_string());
    }
    if mode == Mode::Ambient {
        if app.opt_no_save {
            args.push("--no-save".to_string());
        } else if cfg.no_save == Some(true) {
            args.push("--save".to_string());
        }
        if app.opt_db_enabled {
            let db_str = if let Some(ref custom) = app.custom_db_path {
                custom.clone()
            } else {
                let db_path = match home {
                    Some(h) => h.join(".local/share/voice-input/sessions.db"),
                    None => PathBuf::from("sessions.db"),
                };
                db_path.to_string_lossy().into_owned()
            };
            if db_str.starts_with('-') {
                args.push(format!("--db={}", db_str));
            } else {
                args.push("--db".to_string());
                args.push(db_str);
            }
        }
    }

    CommandSpec {
        program: "voice-input".to_string(),
        args,
    }
}

pub(crate) fn assemble_command(app: &App) -> String {
    let home = text::home_dir();
    build_command_spec(app, home.as_deref()).to_shell_string()
}

/// Merges the wizard's active selections into `app.base_config` so existing
/// fields not edited in the wizard (such as `silence_ms`, custom `db` path, or
/// other modes' flags) are preserved rather than clobbered.
pub(crate) fn build_user_config(app: &App, home: Option<&Path>) -> UserConfig {
    let mode = app
        .selected_mode
        .unwrap_or_else(|| Mode::from_cursor(app.mode_cursor));
    let mut out = app.base_config.clone();
    out.mode = Some(mode.as_str().to_string());
    out.model = Some(app.model().to_string());
    out.model_path = app.custom_model_path().map(str::to_string);
    out.language = Some(app.language().to_string());

    match mode {
        Mode::Type => {
            out.submit = Some(app.opt_submit);
            out.auto_stop = Some(app.opt_auto_stop);
        }
        Mode::Print | Mode::Clip => {
            out.auto_stop = Some(app.opt_auto_stop);
        }
        Mode::Ambient => {
            out.no_save = Some(app.opt_no_save);
            out.db = if app.opt_db_enabled {
                Some(app.custom_db_path.clone().unwrap_or_else(|| {
                    match home {
                        Some(h) => h.join(".local/share/voice-input/sessions.db"),
                        None => PathBuf::from("sessions.db"),
                    }
                    .to_string_lossy()
                    .into_owned()
                }))
            } else {
                None
            };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_spec_default_type_and_submit() {
        let mut app = App::with_theme(Vec::new(), 0);
        assert_eq!(
            build_command_spec(&app, Some(Path::new("/home/alice"))).to_shell_string(),
            "voice-input"
        );

        app.selected_mode = Some(Mode::Type);
        assert_eq!(
            build_command_spec(&app, Some(Path::new("/home/alice"))).to_shell_string(),
            "voice-input --mode type"
        );

        app.opt_submit = true;
        app.opt_model_idx = 2; // medium
        let spec = build_command_spec(&app, Some(Path::new("/home/alice")));
        assert_eq!(
            spec.args,
            vec!["--mode", "type", "--model", "medium", "--submit"]
        );
        assert_eq!(
            spec.to_shell_string(),
            "voice-input --mode type --model medium --submit"
        );
    }

    #[test]
    fn command_spec_ambient_db_shell_quotes_unsafe_home() {
        let mut app = App::with_theme(Vec::new(), 0);
        app.selected_mode = Some(Mode::Ambient);
        app.opt_no_save = true;
        app.opt_db_enabled = true;

        // Clean path stays unquoted
        let clean = build_command_spec(&app, Some(Path::new("/home/alice")));
        assert_eq!(
            clean.to_shell_string(),
            "voice-input --mode ambient --no-save --db /home/alice/.local/share/voice-input/sessions.db"
        );

        // Path with spaces and shell metacharacters is safely quoted in display/clipboard
        // AND kept as a discrete argv element in CommandSpec.args!
        let tricky_home = Path::new("/home/alice $(rm -rf /);'bad");
        let spec = build_command_spec(&app, Some(tricky_home));
        assert_eq!(
            spec.args.last().unwrap(),
            "/home/alice $(rm -rf /);'bad/.local/share/voice-input/sessions.db"
        );
        assert_eq!(
            spec.to_shell_string(),
            "voice-input --mode ambient --no-save --db '/home/alice $(rm -rf /);'\\''bad/.local/share/voice-input/sessions.db'"
        );
    }

    #[test]
    fn command_spec_ambient_db_without_home_avoids_root_path() {
        let mut app = App::with_theme(Vec::new(), 0);
        app.selected_mode = Some(Mode::Ambient);
        app.opt_db_enabled = true;

        let spec = build_command_spec(&app, None);
        assert_eq!(spec.args, vec!["--mode", "ambient", "--db", "sessions.db"]);
    }

    #[test]
    fn command_spec_guards_hyphen_home_and_newline_home() {
        let mut app = App::with_theme(Vec::new(), 0);
        app.selected_mode = Some(Mode::Ambient);
        app.opt_db_enabled = true;

        let hyphen = build_command_spec(&app, Some(Path::new("-evil")));
        assert_eq!(
            hyphen.args,
            vec![
                "--mode",
                "ambient",
                "--db=-evil/.local/share/voice-input/sessions.db",
            ]
        );

        let newline_home = Path::new("/home/alice\nrm -rf /");
        let shell = build_command_spec(&app, Some(newline_home)).to_shell_string();
        assert!(!shell.contains('\n'), "clipboard command must be single-line");
    }

    #[test]
    fn command_spec_custom_model_path_overrides_model_and_quotes_safely() {
        let mut app = App::with_theme(Vec::new(), 0);
        app.selected_mode = Some(Mode::Print);
        app.opt_model_idx = 2; // medium (overridden by --model-path)
        app.opt_model_path = "/opt/my models/ggml-custom.bin".to_string();

        let spec = build_command_spec(&app, Some(Path::new("/home/alice")));
        assert_eq!(
            spec.args,
            vec!["--mode", "print", "--model-path", "/opt/my models/ggml-custom.bin"]
        );
        assert_eq!(
            spec.to_shell_string(),
            "voice-input --mode print --model-path '/opt/my models/ggml-custom.bin'"
        );

        app.opt_model_path = "-leading-dash.bin".to_string();
        let dash = build_command_spec(&app, Some(Path::new("/home/alice")));
        assert_eq!(
            dash.args,
            vec!["--mode", "print", "--model-path=-leading-dash.bin"]
        );
    }

    #[test]
    fn command_spec_and_user_config_include_lang_and_auto_stop() {
        let mut app = App::with_theme(Vec::new(), 0);
        app.selected_mode = Some(Mode::Clip);
        app.opt_auto_stop = true;
        app.opt_lang_idx = 1; // auto
        app.opt_model_idx = 3; // small

        let spec = build_command_spec(&app, Some(Path::new("/home/alice")));
        assert_eq!(
            spec.args,
            vec![
                "--mode",
                "clip",
                "--model",
                "small",
                "--auto-stop",
                "--lang",
                "auto"
            ]
        );

        let cfg = build_user_config(&app, Some(Path::new("/home/alice")));
        assert_eq!(cfg.mode.as_deref(), Some("clip"));
        assert_eq!(cfg.model.as_deref(), Some("small"));
        assert_eq!(cfg.language.as_deref(), Some("auto"));
        assert_eq!(cfg.auto_stop, Some(true));
        assert_eq!(cfg.submit, None);
        assert_eq!(cfg.no_save, None);
    }

    #[test]
    fn build_user_config_preserves_unmodified_fields_and_command_overrides_config_defaults() {
        let existing = UserConfig {
            mode: Some("type".to_string()),
            model: Some("medium".to_string()),
            model_path: Some("/opt/old.bin".to_string()),
            language: Some("es".to_string()),
            db: Some("/data/notes.db".to_string()),
            auto_stop: Some(true),
            silence_ms: Some(1200),
            submit: Some(true),
            no_save: Some(true),
        };
        let mut app = App::with_theme_and_config(Vec::new(), 0, &existing);
        app.selected_mode = Some(Mode::Type);
        // User resets back to defaults: large-v3, en, no custom model_path, submit=false, auto_stop=false
        app.opt_model_idx = 0; // large-v3
        app.opt_lang_idx = 0; // en
        app.opt_model_path.clear();
        app.opt_submit = false;
        app.opt_auto_stop = false;

        // Command spec MUST emit explicit flags to override existing config.toml!
        let spec = build_command_spec(&app, Some(Path::new("/home/alice")));
        assert_eq!(
            spec.args,
            vec![
                "--mode",
                "type",
                "--model",
                "large-v3",
                "--no-submit",
                "--no-auto-stop",
                "--lang",
                "en",
            ]
        );

        // Saving Type mode preserves silence_ms, custom db, and ambient no_save
        let merged = build_user_config(&app, Some(Path::new("/home/alice")));
        assert_eq!(merged.silence_ms, Some(1200));
        assert_eq!(merged.db.as_deref(), Some("/data/notes.db"));
        assert_eq!(merged.no_save, Some(true));
        assert_eq!(merged.submit, Some(false));
        assert_eq!(merged.auto_stop, Some(false));
    }
}
