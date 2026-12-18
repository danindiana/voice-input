use std::time::Instant;

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Gauge, List, ListItem, Paragraph, Sparkline},
    Frame,
};
use voice_ambient::audio::rms_to_percent;
use voice_ambient::text;

use crate::ambient::app::{App, StatusLevel};

pub(crate) fn ui(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // header: REC + title + elapsed
            Constraint::Length(4), // audio: sparkline waveform + level gauge
            Constraint::Min(4),    // transcript waterfall
            Constraint::Length(3), // footer: status / stats / db
        ])
        .split(area);

    draw_header(frame, app, chunks[0]);
    draw_audio(frame, app, chunks[1]);
    draw_transcript(frame, app, chunks[2]);
    draw_footer(frame, app, chunks[3]);
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let (rec, rec_color) = if app.fatal_error {
        ("■ ERR", t.err)
    } else if app.blink {
        ("● REC", t.rec_on)
    } else {
        ("○ REC", t.dim)
    };
    let line = Line::from(vec![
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
        Span::styled(app.elapsed_str(), Style::default().fg(t.text)),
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

fn draw_audio(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Length(2)])
        .split(area);

    frame.render_widget(
        Sparkline::default()
            .block(
                Block::default()
                    .borders(Borders::LEFT | Borders::RIGHT | Borders::TOP)
                    .title(" waveform "),
            )
            .data(&app.level_history)
            .style(Style::default().fg(t.success)),
        rows[0],
    );

    // Gauge colors remain semantic (green=low, yellow=medium, red=high audio level)
    let pct = rms_to_percent(app.current_rms);
    let bar_color = if pct > 75 {
        Color::Red
    } else if pct > 40 {
        Color::Yellow
    } else {
        Color::Green
    };
    frame.render_widget(
        Gauge::default()
            .block(Block::default().borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM))
            .gauge_style(Style::default().fg(bar_color).bg(Color::Black))
            .percent(pct),
        rows[1],
    );
}

fn draw_transcript(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let height = area.height.saturating_sub(2) as usize;
    let now = Instant::now();

    let items: Vec<ListItem> = app
        .utterances
        .iter()
        .rev()
        .take(height)
        .rev()
        .map(|u| {
            let age = now.saturating_duration_since(u.born).as_secs();
            // Newest text uses theme primary, aging through text → gray → dim
            let color = match age {
                0..=4 => t.primary,
                5..=19 => t.text,
                20..=59 => Color::Gray,
                _ => t.dim,
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{} ", text::sanitize_single_line(&u.timestamp)),
                    Style::default().fg(t.dim),
                ),
                Span::styled(text::sanitize_single_line(&u.text), Style::default().fg(color)),
            ]))
        })
        .collect();

    frame.render_widget(
        List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(" transcript "),
        ),
        area,
    );
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let db_span = match &app.db_path {
        Some(p) => Span::styled(
            format!("DB: {}  ", text::sanitize_single_line(p)),
            Style::default().fg(t.primary),
        ),
        None => Span::styled("DB: off  ", Style::default().fg(t.dim)),
    };
    let save_span = match &app.transcript_path {
        Some(p) => {
            let name = std::path::Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(p.as_str());
            Span::styled(
                format!("SAVE: {}  ", text::sanitize_single_line(name)),
                Style::default().fg(t.success),
            )
        }
        None => Span::styled("SAVE: off  ", Style::default().fg(t.dim)),
    };
    let status_color = match app.status_level {
        StatusLevel::Ok => t.success,
        StatusLevel::Warn => t.warn,
        StatusLevel::Err => t.err,
    };
    let status_display = text::truncate_chars(&text::sanitize_single_line(&app.status_msg), 48);
    let line = Line::from(vec![
        Span::styled(status_display, Style::default().fg(status_color)),
        Span::raw("  │  "),
        Span::styled(
            format!("words: {}  utt: {}", app.word_count, app.utt_count),
            Style::default().fg(t.secondary),
        ),
        Span::raw("  │  "),
        db_span,
        Span::raw("  │  "),
        save_span,
        Span::styled("  t: [", Style::default().fg(t.dim)),
        Span::styled(
            t.name,
            Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
        ),
        Span::styled("]  ", Style::default().fg(t.dim)),
        Span::styled("q / Ctrl-C: stop", Style::default().fg(t.dim)),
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
    use ratatui::{backend::TestBackend, Terminal};
    use std::time::Duration;

    #[test]
    fn ambient_ui_renders_safely_on_tiny_and_hostile_inputs() {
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

        // 1. Empty state (0 utterances, empty level_history)
        let mut empty_app = App::with_theme(None, None, usize::MAX);
        empty_app.level_history.clear();
        empty_app.current_rms = f64::NAN;
        for (w, h) in sizes {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| ui(f, &empty_app)).unwrap();
        }

        // 2. Hostile state: future Instant, ANSI escapes, control chars, long CJK/emoji
        let mut app = App::with_theme(
            Some("/tmp/\x1b[31m日本語🎤/sessions.db".to_string()),
            Some("/tmp/transcript_\x1b]0;pwn\x07_テスト.txt".to_string()),
            0,
        );
        app.status_msg = "\x1b[2J\r\nRecording\x07\0日本語".to_string();
        app.current_rms = f64::INFINITY;
        let long_cjk = "日本語テスト🎤🔊👨‍👩‍👧‍👦 café ".repeat(40);
        app.utterances.push_back(Utterance {
            timestamp: "\x1b[31m12:34:56\x1b[0m".to_string(),
            text: format!("\x1b[32m{}\r\n\x07\0", long_cjk),
            // Future Instant: previously panicked in `now.duration_since(u.born)`!
            born: Instant::now() + Duration::from_secs(60),
        });

        for (w, h) in sizes {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| ui(f, &app)).unwrap();
            // Verify no raw ESC or NUL control bytes leaked into rendered cells
            for cell in term.backend().buffer().content() {
                assert!(!cell.symbol().contains('\x1b'));
                assert!(!cell.symbol().contains('\0'));
                assert!(!cell.symbol().contains('\x07'));
            }
        }
    }
}
