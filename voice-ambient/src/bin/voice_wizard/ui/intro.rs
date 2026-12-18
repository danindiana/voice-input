use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph},
    Frame,
};
use voice_ambient::text;
use voice_ambient::theme::Theme;

use crate::state::{App, CheckStatus};

// ANSI Shadow block-character art for the wizard Welcome banner.
const BANNER_VOICE: &[&str] = &[
    "██╗   ██╗ ██████╗ ██╗ ██████╗███████╗",
    "██║   ██║██╔═══██╗██║██╔════╝██╔════╝",
    "██║   ██║██║   ██║██║██║     █████╗  ",
    "╚██╗ ██╔╝██║   ██║██║██║     ██╔══╝  ",
    " ╚████╔╝ ╚██████╔╝██║╚██████╗███████╗",
    "  ╚═══╝   ╚═════╝ ╚═╝ ╚═════╝╚══════╝",
];
const BANNER_TAG: &str = "  speak  ▸  whisper.cpp + cuda  ▸  type  ·  pure rust";

pub(super) fn draw_welcome(frame: &mut Frame, area: Rect, t: &Theme) {
    // Banner block = 6 art lines + 1 tagline line + 2 border = 9 rows
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(9),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(area);

    let mut art_lines: Vec<Line> = BANNER_VOICE
        .iter()
        .map(|l| {
            Line::from(Span::styled(
                *l,
                Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
            ))
        })
        .collect();
    art_lines.push(Line::from(Span::styled(
        BANNER_TAG,
        Style::default().fg(t.secondary),
    )));

    frame.render_widget(
        Paragraph::new(art_lines)
            .alignment(Alignment::Center)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(t.primary)),
            ),
        chunks[0],
    );

    frame.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            Line::from(vec![
                Span::styled("  This wizard ", Style::default().fg(t.text)),
                Span::styled("checks prerequisites", Style::default().fg(t.primary)),
                Span::styled(", helps you ", Style::default().fg(t.text)),
                Span::styled("pick a mode", Style::default().fg(t.primary)),
                Span::styled(", and ", Style::default().fg(t.text)),
                Span::styled("builds the command", Style::default().fg(t.primary)),
                Span::styled(" to run.", Style::default().fg(t.text)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("  Modes:  ", Style::default().fg(t.dim)),
                Span::styled("type", Style::default().fg(t.secondary)),
                Span::styled(" (→ active window)   ", Style::default().fg(t.dim)),
                Span::styled("print", Style::default().fg(t.secondary)),
                Span::styled(" (→ stdout)   ", Style::default().fg(t.dim)),
                Span::styled("clip", Style::default().fg(t.secondary)),
                Span::styled(" (→ clipboard)   ", Style::default().fg(t.dim)),
                Span::styled("ambient", Style::default().fg(t.secondary)),
                Span::styled(" (continuous TUI)", Style::default().fg(t.dim)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("  Audio:  ", Style::default().fg(t.dim)),
                Span::styled(
                    "press Enter to stop recording",
                    Style::default().fg(t.text),
                ),
                Span::styled(
                    "  ·  max 65 s  ·  low beep = start, high beep = done",
                    Style::default().fg(t.dim),
                ),
            ]),
        ]),
        chunks[1],
    );

    frame.render_widget(
        Paragraph::new(Span::styled(
            "  → / Enter: continue   q: quit",
            Style::default().fg(t.dim),
        )),
        chunks[2],
    );
}

pub(super) fn draw_system_check(frame: &mut Frame, app: &App, area: Rect, t: &Theme) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Span::styled(
            "  System Prerequisites",
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )),
        chunks[0],
    );

    let items: Vec<ListItem> = app
        .checks
        .iter()
        .map(|c| {
            let (glyph, glyph_color) = match c.status {
                CheckStatus::Pass => ("[OK]", t.success),
                CheckStatus::Warn => ("[!!]", t.warn),
                CheckStatus::Fail => ("[XX]", t.err),
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  {} ", glyph),
                    Style::default()
                        .fg(glyph_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{:<24}", c.label), Style::default().fg(t.text)),
                Span::styled(
                    text::sanitize_single_line(&c.detail),
                    Style::default().fg(t.dim),
                ),
            ]))
        })
        .collect();

    frame.render_widget(
        List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(" checks "),
        ),
        chunks[1],
    );

    let pass = app
        .checks
        .iter()
        .filter(|c| c.status == CheckStatus::Pass)
        .count();
    let warn = app
        .checks
        .iter()
        .filter(|c| c.status == CheckStatus::Warn)
        .count();
    let fail = app
        .checks
        .iter()
        .filter(|c| c.status == CheckStatus::Fail)
        .count();
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::raw("  "),
                Span::styled(format!("{} passed  ", pass), Style::default().fg(t.success)),
                Span::styled(format!("{} warning  ", warn), Style::default().fg(t.warn)),
                Span::styled(format!("{} failed", fail), Style::default().fg(t.err)),
            ]),
            Line::from(Span::styled(
                "  ← back   r: re-check   → continue (warnings are non-fatal)",
                Style::default().fg(t.dim),
            )),
        ]),
        chunks[2],
    );
}
