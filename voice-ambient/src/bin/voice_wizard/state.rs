use crossterm::event::{KeyCode, KeyModifiers};
use voice_ambient::theme::{self, Theme, THEMES};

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
}

pub(crate) const MODELS: &[&str] = &["large-v3", "large-v2", "medium", "small", "base", "tiny"];

pub(crate) struct App {
    pub(crate) page: Page,
    pub(crate) checks: Vec<CheckResult>,
    pub(crate) mode_cursor: usize,
    pub(crate) selected_mode: Option<Mode>,
    pub(crate) opt_submit: bool,
    pub(crate) opt_no_save: bool,
    pub(crate) opt_db_enabled: bool,
    pub(crate) opt_model_idx: usize,
    pub(crate) opt_model_path: String,
    pub(crate) editing_model_path: bool,
    pub(crate) opt_cursor: usize,
    pub(crate) launch_status: Option<LaunchStatus>,
    pub(crate) theme_idx: usize,
    pub(crate) quit: bool,
}

impl App {
    pub(crate) fn new(checks: Vec<CheckResult>) -> Self {
        Self::with_theme(checks, theme::load_theme_idx())
    }

    pub(crate) fn with_theme(checks: Vec<CheckResult>, theme_idx: usize) -> Self {
        App {
            page: Page::Welcome,
            checks,
            mode_cursor: 0,
            selected_mode: None,
            opt_submit: false,
            opt_no_save: false,
            opt_db_enabled: false,
            opt_model_idx: 0,
            opt_model_path: String::new(),
            editing_model_path: false,
            opt_cursor: 0,
            launch_status: None,
            theme_idx: theme_idx % THEMES.len(),
            quit: false,
        }
    }

    pub(crate) fn model(&self) -> &'static str {
        MODELS[self.opt_model_idx % MODELS.len()]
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
        Mode::Type => 3,         // --submit, --model, --model-path
        Mode::Print | Mode::Clip => 2, // --model, --model-path
        Mode::Ambient => 4,      // --no-save, --db, --model, --model-path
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
    match mode {
        Mode::Type => match app.opt_cursor {
            0 => app.opt_submit = !app.opt_submit,
            1 => app.opt_model_idx = (app.opt_model_idx + 1) % MODELS.len(),
            _ => {}
        },
        Mode::Print | Mode::Clip => {
            if app.opt_cursor == 0 {
                app.opt_model_idx = (app.opt_model_idx + 1) % MODELS.len();
            }
        }
        Mode::Ambient => match app.opt_cursor {
            0 => app.opt_no_save = !app.opt_no_save,
            1 => app.opt_db_enabled = !app.opt_db_enabled,
            2 => app.opt_model_idx = (app.opt_model_idx + 1) % MODELS.len(),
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
        }
        KeyCode::Backspace => {
            app.opt_model_path.pop();
        }
        KeyCode::Char('u') if mods.contains(KeyModifiers::CONTROL) => {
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
                }
                KeyCode::Right | KeyCode::Enter => advance_page(app),
                KeyCode::Left => retreat_page(app),
                _ => {}
            }
        }
        Page::Welcome | Page::SystemCheck => match code {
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

        // Cursor 2: --model
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.opt_cursor, 2);
        assert_eq!(app.model(), "large-v3");
        handle_key(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
        assert_eq!(app.model(), "large-v2");

        // Cursor 3: --model-path (and clamp beyond max)
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        handle_key(&mut app, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(app.opt_cursor, 3);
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
            handle_key(&mut app, KeyCode::Char('t'), KeyModifiers::NONE),
            WizardAction::SaveTheme(1)
        );

        assert_eq!(
            handle_key(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL),
            WizardAction::None
        );
        assert!(app.quit);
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
