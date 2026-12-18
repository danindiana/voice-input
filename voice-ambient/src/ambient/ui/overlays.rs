use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::ambient::app::App;

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(height.min(area.height)),
            Constraint::Min(0),
        ])
        .split(area);
    let horiz = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1]);
    horiz[1]
}

pub(super) fn draw_help_overlay(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let popup = centered_rect(72, 17, area);
    if popup.width < 10 || popup.height < 5 {
        return;
    }

    let rows: &[(&str, &str)] = &[
        ("Space / p", "Pause or resume microphone capture"),
        ("↑ / ↓ / PgUp / PgDn", "Scroll transcript history (Live) or sessions (History)"),
        ("Home / End", "Jump to oldest / snap back to LIVE bottom"),
        ("/", "Filter live utterances by substring (Esc clears)"),
        ("y / Y", "Copy focused utterance / copy entire transcript"),
        ("Tab", "Switch between Live view and SQLite History browser"),
        ("r", "Refresh SQLite sessions (in History tab)"),
        ("t", "Cycle color theme (persisted to ~/.config/voice-input/theme)"),
        ("?", "Toggle this help overlay"),
        ("q / Esc / Ctrl-C", "Save session and quit"),
    ];

    let mut lines: Vec<Line> = Vec::with_capacity(rows.len() + 2);
    lines.push(Line::from(""));
    for (key, desc) in rows {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:<20}", key),
                Style::default().fg(t.secondary).add_modifier(Modifier::BOLD),
            ),
            Span::styled(*desc, Style::default().fg(t.text)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  Press ? or Esc to close",
        Style::default().fg(t.dim),
    )));

    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(Span::styled(
                    " keybindings ",
                    Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
                )),
        ),
        popup,
    );
}
