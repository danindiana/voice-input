use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Frame,
};
use voice_ambient::text;

use crate::ambient::app::App;
use crate::ambient::ui::live::{display_width, wrap_text_chars};

pub(super) fn draw_history(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();

    if let Some(ref err) = app.history_error {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(Span::styled(
                    format!("  {}", text::sanitize_single_line(err)),
                    Style::default().fg(t.warn),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Example: voice-input --mode ambient --db ~/.local/share/voice-input/sessions.db",
                    Style::default().fg(t.dim),
                )),
                Line::from(Span::styled(
                    "  Press Tab to return to Live view.",
                    Style::default().fg(t.dim),
                )),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(t.primary))
                    .title(" history "),
            ),
            area,
        );
        return;
    }

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
        .split(area);

    // Left pane: sessions list
    let session_items: Vec<ListItem> = if app.history_sessions.is_empty() {
        vec![ListItem::new(Span::styled(
            "  No recorded sessions yet.",
            Style::default().fg(t.dim),
        ))]
    } else {
        app.history_sessions
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let selected = i == app.history_cursor;
                let (fg, bg) = if selected {
                    (t.hi_fg, t.hi_bg)
                } else {
                    (t.text, Color::Reset)
                };
                let date_label = s
                    .started_at
                    .get(0..19)
                    .unwrap_or(&s.started_at)
                    .replace('T', " ");
                let state_tag = if s.ended_at.is_some() { "" } else { " *" };
                let indicator = if selected { "▶ " } else { "  " };
                let line = format!(
                    "{indicator}#{:<3} {} ({}u / {}w){}",
                    s.id,
                    text::sanitize_single_line(&date_label),
                    s.utterance_count,
                    s.word_count,
                    state_tag
                );
                ListItem::new(Line::from(Span::styled(
                    line,
                    Style::default().fg(fg).bg(bg),
                )))
            })
            .collect()
    };

    let mut session_state = ListState::default();
    if !app.history_sessions.is_empty() {
        session_state.select(Some(
            app.history_cursor.min(app.history_sessions.len() - 1),
        ));
    }
    frame.render_stateful_widget(
        List::new(session_items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(" sessions [↑/↓ select · r refresh] "),
        ),
        panes[0],
        &mut session_state,
    );

    // Right pane: cached wrapped utterances for selected session
    let inner_w = panes[1].width.saturating_sub(2) as usize;
    let inner_h = panes[1].height.saturating_sub(2) as usize;

    let mut cache = app.history_wrap_cache.borrow_mut();
    if cache.version != app.history_version || cache.inner_width != inner_w {
        cache.version = app.history_version;
        cache.inner_width = inner_w;
        cache.lines.clear();
        for u in &app.history_utterances {
            let ts = text::format_timestamp_hms(&u.recorded_at);
            let prefix = format!("{} ", text::sanitize_single_line(ts));
            let pcols = display_width(&prefix);
            let body_cols = inner_w.saturating_sub(pcols).max(8);
            let indent = " ".repeat(pcols.min(12));
            for (idx, seg) in wrap_text_chars(&u.text, body_cols).into_iter().enumerate() {
                if idx == 0 {
                    cache.lines.push((prefix.clone(), seg, true));
                } else {
                    cache.lines.push((indent.clone(), seg, false));
                }
            }
        }
    }

    let total_lines = cache.lines.len();
    let max_skip = total_lines.saturating_sub(inner_h.max(1));
    app.history_max_scroll.set(max_skip);
    let skip = app.history_scroll.min(max_skip);

    let visible: Vec<ListItem> = if total_lines == 0 {
        vec![ListItem::new(Span::styled(
            "  (No utterances in this session)",
            Style::default().fg(t.dim),
        ))]
    } else {
        cache
            .lines
            .iter()
            .skip(skip)
            .take(inner_h)
            .map(|(prefix, seg, is_first)| {
                let lead = if *is_first {
                    Span::styled(prefix.clone(), Style::default().fg(t.dim))
                } else {
                    Span::raw(prefix.clone())
                };
                ListItem::new(Line::from(vec![
                    lead,
                    Span::styled(seg.clone(), Style::default().fg(t.text)),
                ]))
            })
            .collect()
    };
    drop(cache);

    let right_title = match app.history_sessions.get(app.history_cursor) {
        Some(s) => format!(
            " session #{} [PgUp/PgDn scroll · y copy] ",
            s.id
        ),
        None => " session transcript ".to_string(),
    };

    frame.render_widget(
        List::new(visible).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.secondary))
                .title(Span::styled(
                    right_title,
                    Style::default().fg(t.secondary).add_modifier(Modifier::BOLD),
                )),
        ),
        panes[1],
    );
}
