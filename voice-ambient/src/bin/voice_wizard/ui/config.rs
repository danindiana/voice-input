use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph},
    Frame,
};
use voice_ambient::text;
use voice_ambient::theme::Theme;
use voice_ambient::whisper_infer;

use crate::command::assemble_command;
use crate::state::{App, LaunchStatus, Mode};

pub(super) fn draw_mode_select(frame: &mut Frame, app: &App, area: Rect, t: &Theme) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Span::styled(
            "  Select a mode:",
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )),
        chunks[0],
    );

    let items: Vec<ListItem> = Mode::ALL
        .iter()
        .enumerate()
        .map(|(i, (_, name, desc))| {
            let selected = i == app.mode_cursor;
            let (fg, bg) = if selected {
                (t.hi_fg, t.hi_bg)
            } else {
                (t.text, Color::Reset)
            };
            let indicator = if selected { "▶ " } else { "  " };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{}  {:<8}  —  ", indicator, name),
                    Style::default().fg(fg).bg(bg),
                ),
                Span::styled(
                    *desc,
                    Style::default()
                        .fg(if selected { t.hi_fg } else { t.dim })
                        .bg(bg),
                ),
            ]))
        })
        .collect();

    frame.render_widget(
        List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(" modes "),
        ),
        chunks[1],
    );

    frame.render_widget(
        Paragraph::new(Span::styled(
            "  ↑/↓: select   Enter / →: confirm   ← back",
            Style::default().fg(t.dim),
        )),
        chunks[2],
    );
}

fn build_option_items(app: &App, mode: Mode, t: &Theme) -> Vec<ListItem<'static>> {
    let auto_stop_row = (
        "--auto-stop",
        if app.opt_auto_stop {
            "[x] stop recording automatically after silence"
        } else {
            "[ ] manual stop with Enter"
        }
        .to_string(),
    );

    let lang_row = (
        "--lang",
        format!(
            "[{}]  Space to cycle: {}",
            app.language(),
            app.lang_choices.join(" → ")
        ),
    );

    let installed_badge = match app.current_model_installed_size() {
        Some(bytes) => format!("✓ {}", whisper_infer::format_bytes_human(bytes)),
        None => "✗ not downloaded".to_string(),
    };

    let model_row = (
        "--model",
        if app.custom_model_path().is_some() {
            format!("[{}]  (overridden by --model-path)", app.model())
        } else {
            format!(
                "[{}] ({installed_badge})  Space: {}",
                app.model(),
                app.model_choices.join(" → ")
            )
        },
    );

    let model_path_row = (
        "--model-path",
        if app.editing_model_path {
            format!(
                "[{}▏]  Enter/Esc: done · Ctrl-U: clear",
                text::sanitize_single_line(&app.opt_model_path)
            )
        } else if let Some(mp) = app.custom_model_path() {
            let exists_tag = if app.model_path_exists {
                "found"
            } else {
                "not found"
            };
            format!(
                "[{}] ({exists_tag})  Space: edit · Backspace: clear",
                text::sanitize_single_line(mp)
            )
        } else {
            "[default]  Space: set custom GGML .bin path".to_string()
        },
    );

    let rows: Vec<(&'static str, String)> = match mode {
        Mode::Type => vec![
            (
                "--submit",
                if app.opt_submit {
                    "[x] send Return after typing"
                } else {
                    "[ ] do not send Return"
                }
                .to_string(),
            ),
            auto_stop_row,
            lang_row,
            model_row,
            model_path_row,
        ],
        Mode::Print | Mode::Clip => vec![auto_stop_row, lang_row, model_row, model_path_row],
        Mode::Ambient => vec![
            (
                "--no-save",
                if app.opt_no_save {
                    "[x] transcript auto-save disabled"
                } else {
                    "[ ] transcript auto-saved to ~/.local/share/voice-input/transcripts/"
                }
                .to_string(),
            ),
            (
                "--db",
                if app.opt_db_enabled {
                    "[x] SQLite session logging on"
                } else {
                    "[ ] SQLite session logging off"
                }
                .to_string(),
            ),
            lang_row,
            model_row,
            model_path_row,
        ],
    };

    rows.into_iter()
        .enumerate()
        .map(|(idx, (flag, val))| {
            let focused = app.opt_cursor == idx;
            let style = if focused {
                Style::default().fg(t.primary).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(t.text)
            };
            let indicator = if focused { "▶ " } else { "  " };
            ListItem::new(Line::from(vec![Span::styled(
                format!("{}  {:<14}  {}", indicator, flag, val),
                style,
            )]))
        })
        .collect()
}

pub(super) fn draw_options(frame: &mut Frame, app: &App, area: Rect, t: &Theme) {
    let Some(mode) = app.selected_mode else {
        return;
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(3),
            Constraint::Length(2),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "  Options for mode: ",
                Style::default().fg(t.text).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                mode.as_str(),
                Style::default().fg(t.primary).add_modifier(Modifier::BOLD),
            ),
        ])),
        chunks[0],
    );

    let items = build_option_items(app, mode, t);
    frame.render_widget(
        List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.primary))
                .title(" options "),
        ),
        chunks[1],
    );

    let cmd = text::sanitize_single_line(&assemble_command(app));
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("  {}", cmd),
            Style::default().fg(t.secondary),
        )))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.secondary))
                .title(" command preview "),
        ),
        chunks[2],
    );

    let hint = if app.editing_model_path {
        "  Type path · Backspace: delete · Ctrl-U: clear · Enter / Esc: finish editing"
    } else {
        "  ↑/↓: move   Space: toggle / edit   Backspace: clear path   → / Enter: continue   ← back"
    };
    frame.render_widget(
        Paragraph::new(Span::styled(hint, Style::default().fg(t.dim))),
        chunks[3],
    );
}

pub(super) fn draw_launch(frame: &mut Frame, app: &App, area: Rect, t: &Theme) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(area);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "  ✓ Ready!  ",
                Style::default().fg(t.success).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Copy the command below or launch it directly.",
                Style::default().fg(t.text),
            ),
        ]))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.success)),
        ),
        chunks[1],
    );

    let cmd = text::sanitize_single_line(&assemble_command(app));
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("  {}", cmd),
            Style::default()
                .fg(t.secondary)
                .add_modifier(Modifier::BOLD),
        )))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(t.secondary))
                .title(" command "),
        ),
        chunks[2],
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("[C] Copy   ", Style::default().fg(t.primary)),
            Span::styled("[L] Launch now   ", Style::default().fg(t.success)),
            Span::styled("[S] Save defaults   ", Style::default().fg(t.secondary)),
            Span::styled("[←] Back   ", Style::default().fg(t.text)),
            Span::styled("[Q] Quit", Style::default().fg(t.dim)),
        ])),
        chunks[4],
    );

    if let Some(status) = &app.launch_status {
        let (msg, color) = match status {
            LaunchStatus::Ok(m) => (m.as_str(), t.success),
            LaunchStatus::Err(m) => (m.as_str(), t.err),
        };
        frame.render_widget(
            Paragraph::new(Span::styled(
                format!("  {}", text::sanitize_single_line(msg)),
                Style::default().fg(color),
            )),
            chunks[5],
        );
    }

    frame.render_widget(
        Paragraph::new(Span::styled(
            "  ← back   q: quit",
            Style::default().fg(t.dim),
        )),
        chunks[6],
    );
}
