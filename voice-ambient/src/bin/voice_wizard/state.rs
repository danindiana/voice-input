use crossterm::event::{KeyCode, KeyModifiers};
use voice_ambient::config::UserConfig;
use voice_ambient::theme::{self, Theme, THEMES};
use voice_ambient::whisper_infer;

const MAX_MODEL_PATH_CHARS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Welcome,
    SystemCheck,
    ModeSelect,
    Options,
    Launch,
}

impl Page {
    pub(crate) const ALL: &'static [(Page, &'static str)] = &[
        (Page::Welcome, "1/5 Welcome"),
        (Page::SystemCheck, "2/5 System Check"),
        (Page::ModeSelect, "3/5 Mode Select"),
        (Page::Options, "4/5 Options"),
        (Page::Launch, "5/5 Launch"),
    ];

    pub(crate) fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|(p, _)| *p == self)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Type,
    Print,
    Clip,
    Ambient,
}

impl Mode {
    pub(crate) const ALL: &'static [(Mode, &'static str, &'static str)] = &[
        (
            Mode::Type,
            "type   ",
            "record speech → transcribe → type into active window (X11/Wayland)",
        ),
        (
            Mode::Print,
            "print  ",
            "record speech → transcribe → print to stdout",
        ),
        (
            Mode::Clip,
            "clip   ",
            "record speech → transcribe → copy to clipboard",
        ),
        (
            Mode::Ambient,
            "ambient",
            "continuous ambient TUI  ·  live transcript  ·  SQLite logging",
        ),
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Mode::Type => "type",
            Mode::Print => "print",
            Mode::Clip => "clip",
            Mode::Ambient => "ambient",
        }
    }

    pub(crate) fn from_str_name(s: &str) -> Option<Self> {
        match s {
            "type" => Some(Mode::Type),
            "print" => Some(Mode::Print),
            "clip" => Some(Mode::Clip),
            "ambient" => Some(Mode::Ambient),
            _ => None,
        }
    }

    pub(crate) fn to_cursor(self) -> usize {
        Self::ALL
            .iter()
            .position(|(m, _, _)| *m == self)
            .unwrap_or(0)
    }

    pub(crate) fn from_cursor(cursor: usize) -> Self {
        Self::ALL
            .get(cursor)
            .map(|(m, _, _)| *m)
            .unwrap_or(Mode::Type)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub(crate) struct CheckResult {
    pub(crate) label: &'static str,
    pub(crate) status: CheckStatus,
    pub(crate) detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LaunchStatus {
    Ok(String),
    Err(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WizardAction {
    None,
    Copy,
    Launch,
    SaveTheme(usize),
    RefreshChecks,
    SaveConfig,
}

pub(crate) const MODELS: &[&str] = &["large-v3", "large-v2", "medium", "small", "base", "tiny"];
pub(crate) const LANGUAGES: &[&str] = &["en", "auto", "es", "fr", "de", "ja", "zh"];

pub(crate) struct App {
    pub(crate) page: Page,
    pub(crate) checks: Vec<CheckResult>,
    pub(crate) base_config: UserConfig,
    pub(crate) mode_cursor: usize,
    pub(crate) selected_mode: Option<Mode>,
    pub(crate) opt_submit: bool,
    pub(crate) opt_auto_stop: bool,
    pub(crate) opt_no_save: bool,
    pub(crate) opt_db_enabled: bool,
    pub(crate) custom_db_path: Option<String>,
    pub(crate) lang_choices: Vec<String>,
    pub(crate) opt_lang_idx: usize,
    pub(crate) model_choices: Vec<String>,
    pub(crate) opt_model_idx: usize,
    pub(crate) opt_model_path: String,
    pub(crate) model_path_exists: bool,
    pub(crate) installed_models: Vec<Option<u64>>,
    pub(crate) editing_model_path: bool,
    pub(crate) opt_cursor: usize,
    pub(crate) launch_status: Option<LaunchStatus>,
    pub(crate) theme_idx: usize,
    pub(crate) quit: bool,
}

fn scan_installed_models(models: &[String]) -> Vec<Option<u64>> {
    models
        .iter()
        .map(|m| whisper_infer::installed_model_size(m))
        .collect()
}

impl App {
    pub(crate) fn from_config(checks: Vec<CheckResult>, cfg: &UserConfig) -> Self {
        let mut app = Self::with_theme_and_config(checks, theme::load_theme_idx(), cfg);
        app.refresh_installed_models();
        app
    }

    pub(crate) fn with_theme_and_config(
        checks: Vec<CheckResult>,
        theme_idx: usize,
        cfg: &UserConfig,
    ) -> Self {
        let mode_cursor = cfg
            .mode
            .as_deref()
            .and_then(Mode::from_str_name)
            .map(Mode::to_cursor)
            .unwrap_or(0);

        let mut model_choices: Vec<String> = MODELS.iter().map(|s| (*s).to_string()).collect();
        let opt_model_idx = match cfg.model.as_deref() {
            Some(m) => {
                if let Some(pos) = model_choices.iter().position(|c| c == m) {
                    pos
                } else {
                    model_choices.push(m.to_string());
                    model_choices.len() - 1
                }
            }
            None => 0,
        };

        let mut lang_choices: Vec<String> = LANGUAGES.iter().map(|s| (*s).to_string()).collect();
        let opt_lang_idx = match cfg.language.as_deref() {
            Some(l) => {
                if let Some(pos) = lang_choices.iter().position(|c| c == l) {
                    pos
                } else {
                    lang_choices.push(l.to_string());
                    lang_choices.len() - 1
                }
            }
            None => 0,
        };

        let opt_model_path = cfg.model_path.clone().unwrap_or_default();
        let model_count = model_choices.len();

        App {
            page: Page::Welcome,
            checks,
            base_config: cfg.clone(),
            mode_cursor,
            selected_mode: None,
            opt_submit: cfg.submit.unwrap_or(false),
            opt_auto_stop: cfg.auto_stop.unwrap_or(false),
            opt_no_save: cfg.no_save.unwrap_or(false),
            opt_db_enabled: cfg.db.is_some(),
            custom_db_path: cfg.db.clone(),
            lang_choices,
            opt_lang_idx,
            model_choices,
            opt_model_idx,
            opt_model_path,
            model_path_exists: false,
            installed_models: vec![None; model_count],
            editing_model_path: false,
            opt_cursor: 0,
            launch_status: None,
            theme_idx: theme_idx % THEMES.len(),
            quit: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_theme(checks: Vec<CheckResult>, theme_idx: usize) -> Self {
        Self::with_theme_and_config(checks, theme_idx, &UserConfig::default())
    }

    pub(crate) fn refresh_installed_models(&mut self) {
        self.installed_models = scan_installed_models(&self.model_choices);
        self.refresh_model_path_status();
    }

    pub(crate) fn refresh_model_path_status(&mut self) {
        self.model_path_exists = self
            .custom_model_path()
            .is_some_and(|p| std::path::Path::new(p).is_file());
    }

    pub(crate) fn model(&self) -> &str {
        self.model_choices
            .get(self.opt_model_idx % self.model_choices.len().max(1))
            .map(String::as_str)
            .unwrap_or("large-v3")
    }

    pub(crate) fn current_model_installed_size(&self) -> Option<u64> {
        self.installed_models
            .get(self.opt_model_idx % self.model_choices.len().max(1))
            .copied()
            .flatten()
    }

    pub(crate) fn language(&self) -> &str {
        self.lang_choices
            .get(self.opt_lang_idx % self.lang_choices.len().max(1))
            .map(String::as_str)
            .unwrap_or("en")
    }

    pub(crate) fn custom_model_path(&self) -> Option<&str> {
        let trimmed = self.opt_model_path.trim();
        if trimmed.is_empty() { None } else { Some(trimmed) }
    }

    pub(crate) fn theme(&self) -> &'static Theme {
        theme::theme_at(self.theme_idx)
    }
}

pub(crate) fn option_count(mode: Mode) -> usize {
    match mode {
        Mode::Type => 5,               // --submit, --auto-stop, --lang, --model, --model-path
        Mode::Print | Mode::Clip => 4, // --auto-stop, --lang, --model, --model-path
        Mode::Ambient => 5,            // --no-save, --db, --lang, --model, --model-path
    }
}

pub(crate) fn is_model_path_row(mode: Mode, cursor: usize) -> bool {
    cursor == option_count(mode).saturating_sub(1)
}

pub(crate) fn advance_page(app: &mut App) {
    app.editing_model_path = false;
    match app.page {
        Page::Welcome => app.page = Page::SystemCheck,
        Page::SystemCheck => app.page = Page::ModeSelect,
        Page::ModeSelect => {
            app.selected_mode = Some(Mode::from_cursor(app.mode_cursor));
            app.opt_cursor = 0;
            app.page = Page::Options;
        }
        Page::Options => {
            app.launch_status = None;
            app.page = Page::Launch;
        }
        Page::Launch => {}
    }
}

pub(crate) fn retreat_page(app: &mut App) {
    app.editing_model_path = false;
    match app.page {
        Page::Welcome => {}
        Page::SystemCheck => app.page = Page::Welcome,
        Page::ModeSelect => app.page = Page::SystemCheck,
        Page::Options => app.page = Page::ModeSelect,
        Page::Launch => app.page = Page::Options,
    }
}

pub(crate) fn toggle_current_option(app: &mut App) {
    let Some(mode) = app.selected_mode else {
        return;
    };
    if is_model_path_row(mode, app.opt_cursor) {
        app.editing_model_path = true;
        return;
    }
    let lang_len = app.lang_choices.len().max(1);
    let model_len = app.model_choices.len().max(1);
    match mode {
        Mode::Type => match app.opt_cursor {
            0 => app.opt_submit = !app.opt_submit,
            1 => app.opt_auto_stop = !app.opt_auto_stop,
            2 => app.opt_lang_idx = (app.opt_lang_idx + 1) % lang_len,
            3 => app.opt_model_idx = (app.opt_model_idx + 1) % model_len,
            _ => {}
        },
        Mode::Print | Mode::Clip => match app.opt_cursor {
            0 => app.opt_auto_stop = !app.opt_auto_stop,
            1 => app.opt_lang_idx = (app.opt_lang_idx + 1) % lang_len,
            2 => app.opt_model_idx = (app.opt_model_idx + 1) % model_len,
            _ => {}
        },
        Mode::Ambient => match app.opt_cursor {
            0 => app.opt_no_save = !app.opt_no_save,
            1 => app.opt_db_enabled = !app.opt_db_enabled,
            2 => app.opt_lang_idx = (app.opt_lang_idx + 1) % lang_len,
            3 => app.opt_model_idx = (app.opt_model_idx + 1) % model_len,
            _ => {}
        },
    }
}

fn is_plain_key(mods: KeyModifiers) -> bool {
    !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

fn handle_model_path_edit_key(app: &mut App, code: KeyCode, mods: KeyModifiers) {
    match code {
        KeyCode::Enter | KeyCode::Esc => {
            app.editing_model_path = false;
            app.refresh_model_path_status();
        }
        KeyCode::Backspace => {
            app.opt_model_path.pop();
        }
        KeyCode::Char('u' | 'U') if mods.contains(KeyModifiers::CONTROL) => {
            app.opt_model_path.clear();
        }
        KeyCode::Char(c)
            if is_plain_key(mods)
                && !c.is_control()
                && app.opt_model_path.chars().count() < MAX_MODEL_PATH_CHARS =>
        {
            app.opt_model_path.push(c);
        }
        _ => {}
    }
}

/// Pure key-event state transition. Side effects (clipboard, exec, theme persistence)
/// are returned as a [`WizardAction`] for the caller to execute.
pub(crate) fn handle_key(app: &mut App, code: KeyCode, mods: KeyModifiers) -> WizardAction {
    // Ctrl+C always quits
    if matches!(code, KeyCode::Char('c' | 'C')) && mods.contains(KeyModifiers::CONTROL) {
        app.quit = true;
        return WizardAction::None;
    }

    // Inline text entry for `--model-path` captures normal keys before global shortcuts.
    if app.page == Page::Options && app.editing_model_path {
        handle_model_path_edit_key(app, code, mods);
        return WizardAction::None;
    }

    let plain = is_plain_key(mods);

    // t/T cycles theme from any page (plain key only, not Ctrl+T / Alt+T)
    if plain && matches!(code, KeyCode::Char('t' | 'T')) {
        app.theme_idx = (app.theme_idx + 1) % THEMES.len();
        return WizardAction::SaveTheme(app.theme_idx);
    }

    // Ignore other Ctrl/Alt modified letter chords
    if !plain && matches!(code, KeyCode::Char(_)) {
        return WizardAction::None;
    }

    match app.page {
        Page::Launch => match code {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => app.quit = true,
            KeyCode::Char('c' | 'C') => return WizardAction::Copy,
            KeyCode::Char('l' | 'L') => return WizardAction::Launch,
            KeyCode::Char('s' | 'S') => return WizardAction::SaveConfig,
            KeyCode::Left => retreat_page(app),
            KeyCode::Right | KeyCode::Enter => {}
            _ => {}
        },
        Page::ModeSelect => {
            let max_mode = Mode::ALL.len().saturating_sub(1);
            match code {
                KeyCode::Char('q' | 'Q') | KeyCode::Esc => app.quit = true,
                KeyCode::Up => {
                    app.mode_cursor = app.mode_cursor.saturating_sub(1);
                }
                KeyCode::Down => {
                    if app.mode_cursor < max_mode {
                        app.mode_cursor += 1;
                    }
                }
                KeyCode::Right | KeyCode::Enter => advance_page(app),
                KeyCode::Left => retreat_page(app),
                _ => {}
            }
        }
        Page::Options => {
            let max = app
                .selected_mode
                .map(|m| option_count(m).saturating_sub(1))
                .unwrap_or(0);
            let on_model_path = app
                .selected_mode
                .is_some_and(|m| is_model_path_row(m, app.opt_cursor));
            match code {
                KeyCode::Char('q' | 'Q') | KeyCode::Esc => app.quit = true,
                KeyCode::Up => {
                    app.opt_cursor = app.opt_cursor.saturating_sub(1);
                }
                KeyCode::Down => {
                    if app.opt_cursor < max {
                        app.opt_cursor += 1;
                    }
                }
                KeyCode::Char(' ') => toggle_current_option(app),
                KeyCode::Backspace | KeyCode::Delete if on_model_path => {
                    app.opt_model_path.clear();
                    app.model_path_exists = false;
                }
                KeyCode::Right | KeyCode::Enter => advance_page(app),
                KeyCode::Left => retreat_page(app),
                _ => {}
            }
        }
        Page::SystemCheck => match code {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => app.quit = true,
            KeyCode::Char('r' | 'R') => return WizardAction::RefreshChecks,
            KeyCode::Right | KeyCode::Enter => advance_page(app),
            KeyCode::Left => retreat_page(app),
            _ => {}
        },
        Page::Welcome => match code {
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => app.quit = true,
            KeyCode::Right | KeyCode::Enter => advance_page(app),
            KeyCode::Left => retreat_page(app),
            _ => {}
        },
    }

    WizardAction::None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> App {
        App::with_theme(Vec::new(), 0)
    }

    #[test]
    fn page_navigation_forward_and_back() {
        let mut app = test_app();
        assert_eq!(app.page, Page::Welcome);

        handle_key(&mut app, KeyCode::Left, KeyModifiers::NONE);
        assert_eq!(app.page, Page::Welcome);

        handle_key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.page, Page::SystemCheck);

        handle_key(&mut app, KeyCode::Right, KeyModifiers::NONE);
        assert_eq!(app.page, Page::ModeSelect);

        for _ in 0..10 {
            handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        }
        assert_eq!(app.mode_cursor, 3);
        handle_key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.page, Page::Options);
        assert_eq!(app.selected_mode, Some(Mode::Ambient));

        handle_key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.page, Page::Launch);

        handle_key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.page, Page::Launch);
        assert!(!app.quit);

        handle_key(&mut app, KeyCode::Left, KeyModifiers::NONE);
        assert_eq!(app.page, Page::Options);
        handle_key(&mut app, KeyCode::Left, KeyModifiers::NONE);
        assert_eq!(app.page, Page::ModeSelect);
        handle_key(&mut app, KeyCode::Left, KeyModifiers::NONE);
        assert_eq!(app.page, Page::SystemCheck);
        handle_key(&mut app, KeyCode::Left, KeyModifiers::NONE);
        assert_eq!(app.page, Page::Welcome);
    }

    #[test]
    fn options_toggle_model_cycle_and_model_path_editing() {
        let mut app = test_app();
        app.page = Page::Options;
        app.selected_mode = Some(Mode::Ambient);

        // Cursor 0: --no-save
        assert!(!app.opt_no_save);
        handle_key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert!(app.opt_no_save);

        // Cursor 1: --db
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.opt_cursor, 1);
        handle_key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert!(app.opt_db_enabled);

        // Cursor 2: --lang
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.opt_cursor, 2);
        assert_eq!(app.language(), "en");
        handle_key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert_eq!(app.language(), "auto");

        // Cursor 3: --model
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.opt_cursor, 3);
        assert_eq!(app.model(), "large-v3");
        handle_key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert_eq!(app.model(), "large-v2");

        // Cursor 4: --model-path (and clamp beyond max)
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.opt_cursor, 4);
        handle_key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert!(app.editing_model_path);

        // Typing 'q' and 't' while editing appends characters rather than quitting/cycling theme
        for ch in "/tmp/qt.bin".chars() {
            assert_eq!(
                handle_key(&mut app, KeyCode::Char(ch), KeyModifiers::NONE),
                WizardAction::None
            );
        }
        assert!(!app.quit);
        assert_eq!(app.theme_idx, 0);
        assert_eq!(app.custom_model_path(), Some("/tmp/qt.bin"));

        // Backspace trims last char, Enter exits edit mode
        handle_key(&mut app, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(app.custom_model_path(), Some("/tmp/qt.bi"));
        handle_key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(!app.editing_model_path);
        assert_eq!(app.page, Page::Options);

        // Backspace on the row (not editing) clears the path
        handle_key(&mut app, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(app.custom_model_path(), None);
    }

    #[test]
    fn launch_actions_and_case_insensitive_keys() {
        let mut app = test_app();
        app.page = Page::Launch;

        assert_eq!(
            handle_key(&mut app, KeyCode::Char('C'), KeyModifiers::SHIFT),
            WizardAction::Copy
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('l'), KeyModifiers::NONE),
            WizardAction::Launch
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('L'), KeyModifiers::SHIFT),
            WizardAction::Launch
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('s'), KeyModifiers::NONE),
            WizardAction::SaveConfig
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('S'), KeyModifiers::SHIFT),
            WizardAction::SaveConfig
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('t'), KeyModifiers::NONE),
            WizardAction::SaveTheme(1)
        );

        app.page = Page::SystemCheck;
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('r'), KeyModifiers::NONE),
            WizardAction::RefreshChecks
        );

        assert_eq!(
            handle_key(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL),
            WizardAction::None
        );
        assert!(app.quit);
    }

    #[test]
    fn from_config_preloads_saved_defaults_and_preserves_custom_choices() {
        let cfg = UserConfig {
            mode: Some("clip".to_string()),
            model: Some("large-v3-turbo".to_string()),
            model_path: Some("/opt/custom.bin".to_string()),
            language: Some("ko".to_string()),
            db: Some("/data/notes.db".to_string()),
            auto_stop: Some(true),
            silence_ms: Some(1200),
            submit: Some(true),
            no_save: Some(true),
        };
        let app = App::with_theme_and_config(Vec::new(), 0, &cfg);
        assert_eq!(Mode::from_cursor(app.mode_cursor), Mode::Clip);
        assert_eq!(app.model(), "large-v3-turbo");
        assert_eq!(app.language(), "ko");
        assert_eq!(app.custom_model_path(), Some("/opt/custom.bin"));
        assert_eq!(app.custom_db_path.as_deref(), Some("/data/notes.db"));
        assert!(app.opt_auto_stop);
        assert!(app.opt_submit);
        assert!(app.opt_no_save);
        assert!(app.opt_db_enabled);
    }

    #[test]
    fn modified_letter_chords_do_not_trigger_plain_shortcuts() {
        let mut app = test_app();
        app.page = Page::Launch;

        assert_eq!(
            handle_key(&mut app, KeyCode::Char('t'), KeyModifiers::CONTROL),
            WizardAction::None
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('t'), KeyModifiers::ALT),
            WizardAction::None
        );
        assert_eq!(app.theme_idx, 0);

        assert_eq!(
            handle_key(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL),
            WizardAction::None
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('q'), KeyModifiers::ALT),
            WizardAction::None
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('l'), KeyModifiers::CONTROL),
            WizardAction::None
        );
        assert_eq!(
            handle_key(&mut app, KeyCode::Char('c'), KeyModifiers::ALT),
            WizardAction::None
        );
        assert!(!app.quit);

        assert_eq!(Mode::from_cursor(999), Mode::Type);
    }
}
