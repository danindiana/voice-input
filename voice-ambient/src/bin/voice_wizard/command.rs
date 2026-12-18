use std::path::{Path, PathBuf};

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

    if let Some(mp) = app.custom_model_path() {
        if mp.starts_with('-') {
            args.push(format!("--model-path={mp}"));
        } else {
            args.push("--model-path".to_string());
            args.push(mp.to_string());
        }
    } else if app.model() != "large-v3" {
        args.push("--model".to_string());
        args.push(app.model().to_string());
    }
    if mode == Mode::Type && app.opt_submit {
        args.push("--submit".to_string());
    }
    if mode == Mode::Ambient {
        if app.opt_no_save {
            args.push("--no-save".to_string());
        }
        if app.opt_db_enabled {
            let db_path = match home {
                Some(h) => h.join(".local/share/voice-input/sessions.db"),
                None => PathBuf::from("sessions.db"),
            };
            let db_str = db_path.to_string_lossy().into_owned();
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
}
