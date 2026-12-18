mod config;
mod intro;

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use voice_ambient::theme::Theme;

use crate::state::{App, Page};

pub(crate) fn ui(frame: &mut Frame, app: &App) {
    let t = app.theme();
    let area = frame.area();
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .split(area);

    draw_breadcrumb(frame, app, outer[0], t);
    match app.page {
        Page::Welcome => intro::draw_welcome(frame, outer[1], t),
        Page::SystemCheck => intro::draw_system_check(frame, app, outer[1], t),
        Page::ModeSelect => config::draw_mode_select(frame, app, outer[1], t),
        Page::Options => config::draw_options(frame, app, outer[1], t),
        Page::Launch => config::draw_launch(frame, app, outer[1], t),
    }
    draw_global_footer(frame, outer[2], app, t);
}

fn draw_breadcrumb(frame: &mut Frame, app: &App, area: Rect, t: &Theme) {
    let current_idx = app.page.index();
    let mut spans: Vec<Span> = Vec::new();
    for (i, (_, label)) in Page::ALL.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" → ", Style::default().fg(t.dim)));
        }
        let style = if i == current_idx {
            Style::default().fg(t.primary).add_modifier(Modifier::BOLD)
        } else if i < current_idx {
            Style::default().fg(t.success)
        } else {
            Style::default().fg(t.dim)
        };
        spans.push(Span::styled(*label, style));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary)),
        ),
        area,
    );
}

fn draw_global_footer(frame: &mut Frame, area: Rect, app: &App, t: &Theme) {
    let theme_name = app.theme().name;
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("  q/Esc: quit   ", Style::default().fg(t.dim)),
            Span::styled(
                "t",
                Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(": theme [", Style::default().fg(t.dim)),
            Span::styled(
                theme_name,
                Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
            ),
            Span::styled("]", Style::default().fg(t.dim)),
        ])),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{CheckResult, CheckStatus, LaunchStatus, Mode};
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn wizard_ui_renders_all_pages_on_tiny_and_hostile_inputs() {
        let sizes = [
            (0, 0),
            (1, 1),
            (2, 2),
            (3, 3),
            (10, 3),
            (1, 20),
            (80, 1),
            (120, 40),
        ];

        let hostile_checks = vec![
            CheckResult {
                label: "GPU / CUDA",
                status: CheckStatus::Pass,
                detail: format!("\x1b[31m{}\r\n\x07\0", "日本語テスト🎤🔊👨‍👩‍👧‍👦".repeat(30)),
            },
            CheckResult {
                label: "Whisper model",
                status: CheckStatus::Fail,
                detail: "\x1b]0;pwn\x07missing model".to_string(),
            },
        ];

        let pages = [
            Page::Welcome,
            Page::SystemCheck,
            Page::ModeSelect,
            Page::Options,
            Page::Launch,
        ];
        let modes = [
            None,
            Some(Mode::Type),
            Some(Mode::Print),
            Some(Mode::Clip),
            Some(Mode::Ambient),
        ];

        for checks in [Vec::new(), hostile_checks] {
            for page in pages {
                for selected_mode in modes {
                    let mut app = App::with_theme(checks.clone(), usize::MAX);
                    app.page = page;
                    app.selected_mode = selected_mode;
                    app.opt_auto_stop = true;
                    app.opt_db_enabled = true;
                    app.installed_models[0] = Some(3_095_033_483);
                    app.opt_model_path = "\x1b[31m/tmp/bad\r\n🎤.bin\x07\0".to_string();
                    app.editing_model_path = page == Page::Options;
                    app.launch_status = Some(LaunchStatus::Err(
                        "\x1b[2JClipboard \r\nエラー🎤\x07\0".to_string(),
                    ));

                    for (w, h) in sizes {
                        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
                        term.draw(|f| ui(f, &app)).unwrap();
                        for cell in term.backend().buffer().content() {
                            assert!(!cell.symbol().contains('\x1b'));
                            assert!(!cell.symbol().contains('\0'));
                            assert!(!cell.symbol().contains('\x07'));
                        }
                    }
                }
            }
        }
    }
}
