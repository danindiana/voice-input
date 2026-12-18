mod history;
mod live;
mod overlays;

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use voice_ambient::text;

use crate::ambient::app::{App, StatusLevel, Tab};

pub(crate) fn ui(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // header: REC + title + tabs + telemetry + elapsed
            Constraint::Min(6),    // body: Live or History tab
            Constraint::Length(3), // footer: status / stats / db / theme / help
        ])
        .split(area);

    draw_header(frame, app, chunks[0]);
    match app.active_tab {
        Tab::Live => live::draw_live(frame, app, chunks[1]),
        Tab::History => history::draw_history(frame, app, chunks[1]),
    }
    draw_footer(frame, app, chunks[2]);

    if app.show_help {
        overlays::draw_help_overlay(frame, app, area);
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let (rec, rec_color) = if app.fatal_error {
        ("■ ERR", t.err)
    } else if app.paused {
        ("⏸ PAUSED", t.warn)
    } else if app.blink {
        ("● REC", t.rec_on)
    } else {
        ("○ REC", t.dim)
    };

    let live_style = if app.active_tab == Tab::Live {
        Style::default().fg(t.hi_fg).bg(t.hi_bg).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.dim)
    };
    let hist_style = if app.active_tab == Tab::History {
        Style::default().fg(t.hi_fg).bg(t.hi_bg).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.dim)
    };

    let mut spans = vec![
        Span::styled(
            rec,
            Style::default().fg(rec_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            "voice-input : ambient",
            Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(" Live ", live_style),
        Span::raw(" "),
        Span::styled(" History ", hist_style),
        Span::raw("  "),
        Span::styled(app.elapsed_str(), Style::default().fg(t.text)),
    ];

    if let Some(ref badge) = app.backend_badge {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!("[{}]", text::sanitize_single_line(badge)),
            Style::default().fg(t.secondary),
        ));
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

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let db_span = match &app.db_path {
        Some(p) => {
            let name = std::path::Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(p.as_str());
            Span::styled(
                format!("DB: {}", text::sanitize_single_line(name)),
                Style::default().fg(t.primary),
            )
        }
        None => Span::styled("DB: off", Style::default().fg(t.dim)),
    };
    let save_span = match &app.transcript_path {
        Some(p) => {
            let name = std::path::Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(p.as_str());
            Span::styled(
                format!("SAVE: {}", text::sanitize_single_line(name)),
                Style::default().fg(t.success),
            )
        }
        None => Span::styled("SAVE: off", Style::default().fg(t.dim)),
    };

    let (status_text, status_color) = if let Some(toast) = app.active_toast() {
        (toast.to_string(), t.secondary)
    } else if app.paused {
        ("Paused (Space/p to resume)".to_string(), t.warn)
    } else {
        let color = match app.status_level {
            StatusLevel::Ok => t.success,
            StatusLevel::Warn => t.warn,
            StatusLevel::Err => t.err,
        };
        (app.status_msg.clone(), color)
    };
    let status_display = text::truncate_chars(&text::sanitize_single_line(&status_text), 42);

    let line = Line::from(vec![
        Span::styled(status_display, Style::default().fg(status_color)),
        Span::raw(" │ "),
        Span::styled(
            format!("w:{} u:{}", app.word_count, app.utt_count),
            Style::default().fg(t.secondary),
        ),
        Span::raw(" │ "),
        db_span,
        Span::raw(" │ "),
        save_span,
        Span::styled(" │ t:[", Style::default().fg(t.dim)),
        Span::styled(
            t.name,
            Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
        ),
        Span::styled("] ?:help q:quit", Style::default().fg(t.dim)),
    ]);
    frame.render_widget(
        Paragraph::new(line).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary)),
        ),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ambient::app::Utterance;
    use crate::ambient::db::{HistoryUtterance, SessionSummary};
    use crate::ambient::ui::live::wrap_text_chars;
    use ratatui::{backend::TestBackend, Terminal};
    use std::time::{Duration, Instant};

    #[test]
    fn wrap_text_chars_handles_long_words_utf8_and_zero_width() {
        assert_eq!(wrap_text_chars("hello", 0), vec![""]);
        assert_eq!(wrap_text_chars("", 10), vec![""]);
        assert_eq!(
            wrap_text_chars("one two three four", 9),
            vec!["one two", "three", "four"]
        );
        // Hard-break double-width CJK/emoji by display columns (each char = 2 cols)
        let wrapped = wrap_text_chars("日本語テスト🎤🔊", 4);
        assert_eq!(wrapped, vec!["日本", "語テ", "スト", "🎤🔊"]);
    }

    #[test]
    fn ambient_ui_renders_live_history_search_and_help_on_tiny_and_hostile_inputs() {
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

        let mut app = App::with_theme(
            Some("/tmp/\x1b[31m日本語🎤/sessions.db".to_string()),
            Some("/tmp/transcript_\x1b]0;pwn\x07_テスト.txt".to_string()),
            usize::MAX,
        );
        app.status_msg = "\x1b[2J\r\nRecording\x07\0日本語".to_string();
        app.backend_badge = Some("GPU 1 · \x1b[31mlarge-v3 · 32kHz".to_string());
        app.current_rms = f64::INFINITY;
        let long_cjk = "日本語テスト🎤🔊👨‍👩‍👧‍👦 café ".repeat(40);
        app.utterances.push_back(Utterance {
            timestamp: "\x1b[31m12:34:56\x1b[0m".to_string(),
            text: format!("\x1b[32m{}\r\n\x07\0", long_cjk),
            born: Instant::now() + Duration::from_secs(60),
        });
        app.history_sessions.push(SessionSummary {
            id: 1,
            started_at: "2026-12-17T18:00:00Z".to_string(),
            ended_at: None,
            utterance_count: 1,
            word_count: 5,
        });
        app.history_utterances.push(HistoryUtterance {
            recorded_at: "2026-12-17T18:00:05Z".to_string(),
            text: "\x1b[31mstored utterance\x07".to_string(),
        });

        for tab in [Tab::Live, Tab::History] {
            for show_help in [false, true] {
                for searching in [false, true] {
                    app.active_tab = tab;
                    app.show_help = show_help;
                    app.searching = searching;
                    app.search_query = if searching { "\x1b[31mtest".to_string() } else { String::new() };
                    app.paused = show_help;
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
