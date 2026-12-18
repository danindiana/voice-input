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

use crate::ambient::app::App;

/// Returns the terminal display column width of a string (CJK/emoji = 2 cols).
pub(crate) fn display_width(s: &str) -> usize {
    Span::raw(s).width()
}

fn char_display_width(ch: char) -> usize {
    let mut buf = [0u8; 4];
    display_width(ch.encode_utf8(&mut buf))
}

fn push_hard_wrapped(
    word: &str,
    max_cols: usize,
    current: &mut String,
    cur_width: &mut usize,
    lines: &mut Vec<String>,
) {
    for ch in word.chars() {
        let cw = char_display_width(ch);
        if *cur_width > 0 && cur_width.saturating_add(cw) > max_cols {
            lines.push(std::mem::take(current));
            *cur_width = 0;
        }
        current.push(ch);
        *cur_width = cur_width.saturating_add(cw);
    }
}

/// Word-wraps `content` into lines fitting within `max_cols` terminal display
/// columns (handling double-width CJK and emoji) without ever slicing mid-UTF-8.
pub(crate) fn wrap_text_chars(content: &str, max_cols: usize) -> Vec<String> {
    if max_cols == 0 {
        return vec![String::new()];
    }
    let clean = text::sanitize_single_line(content);
    if clean.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut cur_width: usize = 0;

    for word in clean.split_whitespace() {
        let wcols = display_width(word);
        if cur_width == 0 {
            if wcols <= max_cols {
                current.push_str(word);
                cur_width = wcols;
            } else {
                push_hard_wrapped(word, max_cols, &mut current, &mut cur_width, &mut lines);
            }
        } else if cur_width.saturating_add(1).saturating_add(wcols) <= max_cols {
            current.push(' ');
            current.push_str(word);
            cur_width = cur_width.saturating_add(1).saturating_add(wcols);
        } else {
            lines.push(std::mem::take(&mut current));
            cur_width = 0;
            if wcols <= max_cols {
                current.push_str(word);
                cur_width = wcols;
            } else {
                push_hard_wrapped(word, max_cols, &mut current, &mut cur_width, &mut lines);
            }
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

pub(super) fn draw_live(frame: &mut Frame, app: &App, area: Rect) {
    let show_search = app.searching || !app.search_query.is_empty();
    let chunks = if show_search {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(4), // audio waveform + level gauge
                Constraint::Length(3), // search bar
                Constraint::Min(3),    // transcript waterfall
            ])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(4), // audio waveform + level gauge
                Constraint::Min(4),    // transcript waterfall
            ])
            .split(area)
    };

    draw_audio(frame, app, chunks[0]);
    if show_search {
        draw_search_bar(frame, app, chunks[1]);
        draw_transcript(frame, app, chunks[2]);
    } else {
        draw_transcript(frame, app, chunks[1]);
    }
}

fn draw_audio(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Length(2)])
        .split(area);

    let wave_title = if app.paused {
        " waveform [PAUSED] "
    } else {
        " waveform "
    };
    let wave_color = if app.paused { t.dim } else { t.success };

    frame.render_widget(
        Sparkline::default()
            .block(
                Block::default()
                    .borders(Borders::LEFT | Borders::RIGHT | Borders::TOP)
                    .title(wave_title),
            )
            .data(&app.level_history)
            .style(Style::default().fg(wave_color)),
        rows[0],
    );

    let pct = if app.paused {
        0
    } else {
        rms_to_percent(app.current_rms)
    };
    let bar_color = if app.paused {
        t.dim
    } else if pct > 75 {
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

fn draw_search_bar(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let cursor = if app.searching { "▏" } else { "" };
    let hint = if app.searching {
        "  Enter: apply · Esc: clear"
    } else {
        "  /: edit · Esc: clear"
    };
    let border_color = if app.searching { t.secondary } else { t.dim };
    let query = text::sanitize_single_line(&app.search_query);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" / ", Style::default().fg(t.secondary).add_modifier(Modifier::BOLD)),
            Span::styled(format!("{query}{cursor}"), Style::default().fg(t.text)),
            Span::styled(hint, Style::default().fg(t.dim)),
        ]))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(" filter "),
        ),
        area,
    );
}

fn draw_transcript(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.theme();
    let inner_height = area.height.saturating_sub(2) as usize;
    let inner_width = area.width.saturating_sub(2) as usize;
    let now = Instant::now();

    let filtered = app.filtered_utterances();
    let total = filtered.len();
    let clamped_offset = app.scroll_offset.min(total.saturating_sub(1));
    let end_idx = total.saturating_sub(clamped_offset);

    // Build wrapped lines from newest visible utterance backwards until we fill `inner_height`.
    let mut visual_lines: Vec<ListItem> = Vec::new();
    let mut remaining_rows = inner_height;

    for (pos, u) in filtered[..end_idx].iter().enumerate().rev() {
        if remaining_rows == 0 {
            break;
        }
        let is_focused = clamped_offset > 0 && pos + 1 == end_idx;
        let age = now.saturating_duration_since(u.born).as_secs();
        let text_color = if is_focused {
            t.hi_fg
        } else {
            match age {
                0..=4 => t.primary,
                5..=19 => t.text,
                20..=59 => Color::Gray,
                _ => t.dim,
            }
        };
        let bg = if is_focused { t.hi_bg } else { Color::Reset };

        let ts_clean = text::sanitize_single_line(&u.timestamp);
        let prefix = format!("{ts_clean} ");
        let prefix_cols = display_width(&prefix);
        let body_cols = inner_width.saturating_sub(prefix_cols).max(8);
        let wrapped = wrap_text_chars(&u.text, body_cols);
        let indent = " ".repeat(prefix_cols.min(12));

        let mut utt_items: Vec<ListItem> = Vec::with_capacity(wrapped.len());
        for (line_idx, seg) in wrapped.into_iter().enumerate() {
            let line = if line_idx == 0 {
                Line::from(vec![
                    Span::styled(
                        prefix.clone(),
                        Style::default()
                            .fg(if is_focused { t.hi_fg } else { t.dim })
                            .bg(bg),
                    ),
                    Span::styled(seg, Style::default().fg(text_color).bg(bg)),
                ])
            } else {
                Line::from(vec![
                    Span::styled(indent.clone(), Style::default().bg(bg)),
                    Span::styled(seg, Style::default().fg(text_color).bg(bg)),
                ])
            };
            utt_items.push(ListItem::new(line));
        }

        // Push in reverse so we can reverse the whole vec once at the end.
        for item in utt_items.into_iter().rev() {
            if remaining_rows == 0 {
                break;
            }
            visual_lines.push(item);
            remaining_rows -= 1;
        }
    }
    visual_lines.reverse();

    let title = if !app.search_query.is_empty() {
        if clamped_offset > 0 {
            format!(" transcript [{total} match · SCROLL +{clamped_offset}] ")
        } else {
            format!(" transcript [{total} match · LIVE] ")
        }
    } else if clamped_offset > 0 {
        format!(" transcript [SCROLL +{clamped_offset} · End: live] ")
    } else {
        " transcript [LIVE] ".to_string()
    };

    frame.render_widget(
        List::new(visual_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(title),
        ),
        area,
    );
}
