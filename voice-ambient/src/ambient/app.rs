use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use voice_ambient::audio::rms_to_percent;
use voice_ambient::text::format_timestamp_hms;
use voice_ambient::theme::{self, Theme};

use crate::ambient::db::{self, HistoryUtterance, ReadOnlyDb, SessionSummary};

const LEVEL_HISTORY_LEN: usize = 100;
const MAX_UTTERANCES: usize = 500;
const MAX_SEARCH_CHARS: usize = 128;
const TOAST_TTL: Duration = Duration::from_secs(3);
const HISTORY_SESSION_LIMIT: usize = 100;
const HISTORY_UTTERANCE_LIMIT: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusLevel {
    Ok,
    Warn,
    Err,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Live,
    History,
}

pub(crate) struct Utterance {
    pub(crate) timestamp: String,
    pub(crate) text: String,
    pub(crate) born: Instant,
}

pub(crate) enum Update {
    Status(StatusLevel, String),
    LoadedInfo {
        backend: String,
        model: String,
        sample_rate: u32,
        language: String,
    },
    Level(f64),
    Utterance {
        ts: String,
        text: String,
    },
    SavePath(Option<String>),
    DbDisabled,
    FatalError(String),
    Quit,
}

#[derive(Default)]
pub(crate) struct HistoryWrapCache {
    pub(crate) version: u64,
    pub(crate) inner_width: usize,
    /// `(prefix_or_indent, segment, is_first_line)`
    pub(crate) lines: Vec<(String, String, bool)>,
}

pub(crate) struct App {
    pub(crate) utterances: VecDeque<Utterance>,
    pub(crate) level_history: Vec<u64>, // 0..=100, fed to Sparkline
    pub(crate) current_rms: f64,
    pub(crate) status_level: StatusLevel,
    pub(crate) status_msg: String,
    pub(crate) backend_badge: Option<String>,
    pub(crate) fatal_error: bool,
    pub(crate) paused: bool,
    pub(crate) show_help: bool,
    pub(crate) active_tab: Tab,
    pub(crate) scroll_offset: usize,
    pub(crate) search_query: String,
    pub(crate) searching: bool,
    pub(crate) toast: Option<(String, Instant)>,
    pub(crate) word_count: u64,
    pub(crate) utt_count: u64,
    pub(crate) start: Instant,
    pub(crate) blink: bool,
    pub(crate) last_blink: Instant,
    pub(crate) db_path: Option<String>,
    pub(crate) transcript_path: Option<String>,
    pub(crate) theme_idx: usize,
    pub(crate) history_sessions: Vec<SessionSummary>,
    pub(crate) history_utterances: Vec<HistoryUtterance>,
    pub(crate) history_cursor: usize,
    pub(crate) history_scroll: usize,
    pub(crate) history_max_scroll: Cell<usize>,
    pub(crate) history_version: u64,
    pub(crate) history_wrap_cache: RefCell<HistoryWrapCache>,
    pub(crate) history_error: Option<String>,
}

impl App {
    pub(crate) fn new(db_path: Option<String>, transcript_path: Option<String>) -> Self {
        Self::with_theme(db_path, transcript_path, theme::load_theme_idx())
    }

    pub(crate) fn with_theme(
        db_path: Option<String>,
        transcript_path: Option<String>,
        theme_idx: usize,
    ) -> Self {
        App {
            utterances: VecDeque::new(),
            level_history: vec![0u64; LEVEL_HISTORY_LEN],
            current_rms: 0.0,
            status_level: StatusLevel::Ok,
            status_msg: "Initializing...".to_string(),
            backend_badge: None,
            fatal_error: false,
            paused: false,
            show_help: false,
            active_tab: Tab::Live,
            scroll_offset: 0,
            search_query: String::new(),
            searching: false,
            toast: None,
            word_count: 0,
            utt_count: 0,
            start: Instant::now(),
            blink: true,
            last_blink: Instant::now(),
            db_path,
            transcript_path,
            theme_idx: theme_idx % theme::THEMES.len(),
            history_sessions: Vec::new(),
            history_utterances: Vec::new(),
            history_cursor: 0,
            history_scroll: 0,
            history_max_scroll: Cell::new(0),
            history_version: 0,
            history_wrap_cache: RefCell::new(HistoryWrapCache::default()),
            history_error: None,
        }
    }

    pub(crate) fn theme(&self) -> &'static Theme {
        theme::theme_at(self.theme_idx)
    }

    pub(crate) fn set_status(&mut self, level: StatusLevel, msg: String) {
        self.status_level = level;
        self.status_msg = msg;
    }

    pub(crate) fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub(crate) fn active_toast(&self) -> Option<&str> {
        self.toast
            .as_ref()
            .filter(|(_, ts)| ts.elapsed() < TOAST_TTL)
            .map(|(msg, _)| msg.as_str())
    }

    pub(crate) fn push_level(&mut self, rms: f64) {
        let safe_rms = if rms.is_finite() {
            rms.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.current_rms = safe_rms;
        self.level_history.push(u64::from(rms_to_percent(safe_rms)));
        if self.level_history.len() > LEVEL_HISTORY_LEN {
            self.level_history.remove(0);
        }
    }

    fn matches_search(&self, text: &str) -> bool {
        let q = self.search_query.trim().to_ascii_lowercase();
        q.is_empty() || text.to_ascii_lowercase().contains(&q)
    }

    pub(crate) fn push_utterance(&mut self, ts: String, text: String) {
        let matches = self.matches_search(&text);
        self.word_count = self
            .word_count
            .saturating_add(text.split_whitespace().count() as u64);
        self.utt_count = self.utt_count.saturating_add(1);
        let ts_display = format_timestamp_hms(&ts).to_string();
        self.utterances.push_back(Utterance {
            timestamp: ts_display,
            text,
            born: Instant::now(),
        });
        while self.utterances.len() > MAX_UTTERANCES {
            self.utterances.pop_front();
        }
        if self.scroll_offset > 0 && matches {
            // Keep viewport anchored on the same visible utterance while scrolled back.
            let max_scroll = self.filtered_utterances().len().saturating_sub(1);
            self.scroll_offset = self.scroll_offset.saturating_add(1).min(max_scroll);
        } else if self.scroll_offset > 0 {
            let max_scroll = self.filtered_utterances().len().saturating_sub(1);
            self.scroll_offset = self.scroll_offset.min(max_scroll);
        }
    }

    pub(crate) fn filtered_utterances(&self) -> Vec<&Utterance> {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            self.utterances.iter().collect()
        } else {
            self.utterances
                .iter()
                .filter(|u| u.text.to_ascii_lowercase().contains(&q))
                .collect()
        }
    }

    pub(crate) fn scroll_up(&mut self, amount: usize) {
        let count = self.filtered_utterances().len();
        let max_scroll = count.saturating_sub(1);
        self.scroll_offset = self.scroll_offset.saturating_add(amount).min(max_scroll);
    }

    pub(crate) fn scroll_down(&mut self, amount: usize) {
        self.scroll_offset = self.scroll_offset.saturating_sub(amount);
    }

    pub(crate) fn scroll_to_top(&mut self) {
        self.scroll_offset = self.filtered_utterances().len().saturating_sub(1);
    }

    pub(crate) fn scroll_to_bottom(&mut self) {
        self.scroll_offset = 0;
    }

    pub(crate) fn push_search_char(&mut self, ch: char) {
        if !ch.is_control() && self.search_query.chars().count() < MAX_SEARCH_CHARS {
            self.search_query.push(ch);
            self.scroll_offset = 0;
        }
    }

    /// Returns the currently focused (or latest) utterance text for `y` copy.
    pub(crate) fn focused_utterance_text(&self) -> Option<String> {
        let items = self.filtered_utterances();
        if items.is_empty() {
            return None;
        }
        let idx = items
            .len()
            .saturating_sub(1)
            .saturating_sub(self.scroll_offset.min(items.len() - 1));
        Some(items[idx].text.clone())
    }

    /// Returns all visible (filtered) live utterances formatted with timestamps for `Y` copy.
    pub(crate) fn all_live_text(&self) -> Option<String> {
        let items = self.filtered_utterances();
        if items.is_empty() {
            return None;
        }
        let lines: Vec<String> = items
            .iter()
            .map(|u| format!("[{}] {}", u.timestamp, u.text))
            .collect();
        Some(lines.join("\n"))
    }

    pub(crate) fn clear_history_for_disabled_db(&mut self) {
        self.db_path = None;
        self.history_sessions.clear();
        self.history_utterances.clear();
        self.history_cursor = 0;
        self.history_scroll = 0;
        self.history_max_scroll.set(0);
        self.history_version = self.history_version.wrapping_add(1);
        self.history_error = Some("SQLite database disabled due to error".to_string());
    }

    /// Reloads SQLite session summaries and utterances for the selected session (strictly read-only).
    pub(crate) fn refresh_history(&mut self) {
        let Some(ref path) = self.db_path else {
            self.history_sessions.clear();
            self.history_utterances.clear();
            self.history_version = self.history_version.wrapping_add(1);
            self.history_error = Some("No SQLite database configured (pass --db <path>)".to_string());
            return;
        };
        match db::open_db_readonly(path) {
            Ok(ReadOnlyDb::Opened(conn)) => match db::list_sessions(&conn, HISTORY_SESSION_LIMIT) {
                Ok(sessions) => {
                    self.history_error = None;
                    self.history_sessions = sessions;
                    if self.history_cursor >= self.history_sessions.len() {
                        self.history_cursor = self.history_sessions.len().saturating_sub(1);
                    }
                    self.load_selected_history_session(&conn);
                }
                Err(e) => {
                    self.history_sessions.clear();
                    self.history_utterances.clear();
                    self.history_version = self.history_version.wrapping_add(1);
                    let msg = e.to_string();
                    if msg.contains("no such table") {
                        self.history_error = None;
                    } else {
                        self.history_error = Some(format!("Failed to list sessions: {msg}"));
                    }
                }
            },
            Ok(ReadOnlyDb::NotFound) => {
                self.history_sessions.clear();
                self.history_utterances.clear();
                self.history_version = self.history_version.wrapping_add(1);
                self.history_error = Some(
                    "No database file yet (sessions appear once recording starts)".to_string(),
                );
            }
            Ok(ReadOnlyDb::InMemory) => {
                self.history_sessions.clear();
                self.history_utterances.clear();
                self.history_version = self.history_version.wrapping_add(1);
                self.history_error =
                    Some("History viewer is unavailable for :memory: databases".to_string());
            }
            Err(e) => {
                self.history_sessions.clear();
                self.history_utterances.clear();
                self.history_version = self.history_version.wrapping_add(1);
                self.history_error = Some(e);
            }
        }
    }

    pub(crate) fn select_history_session(&mut self, cursor: usize) {
        if self.history_sessions.is_empty() {
            return;
        }
        self.history_cursor = cursor.min(self.history_sessions.len() - 1);
        self.history_scroll = 0;
        self.history_max_scroll.set(0);
        let Some(ref path) = self.db_path else {
            self.history_utterances.clear();
            self.history_version = self.history_version.wrapping_add(1);
            return;
        };
        match db::open_db_readonly(path) {
            Ok(ReadOnlyDb::Opened(conn)) => {
                self.history_error = None;
                self.load_selected_history_session(&conn);
            }
            Ok(ReadOnlyDb::NotFound) => {
                self.history_utterances.clear();
                self.history_version = self.history_version.wrapping_add(1);
                self.history_error = Some("Database file no longer exists".to_string());
            }
            Ok(ReadOnlyDb::InMemory) => {
                self.history_utterances.clear();
                self.history_version = self.history_version.wrapping_add(1);
                self.history_error =
                    Some("History viewer is unavailable for :memory: databases".to_string());
            }
            Err(e) => {
                self.history_utterances.clear();
                self.history_version = self.history_version.wrapping_add(1);
                self.history_error = Some(e);
            }
        }
    }

    fn load_selected_history_session(&mut self, conn: &rusqlite::Connection) {
        self.history_version = self.history_version.wrapping_add(1);
        if let Some(sess) = self.history_sessions.get(self.history_cursor) {
            match db::load_session_utterances(conn, sess.id, HISTORY_UTTERANCE_LIMIT) {
                Ok(utts) => self.history_utterances = utts,
                Err(e) => {
                    self.history_utterances.clear();
                    self.history_error = Some(format!("Failed to load utterances: {e}"));
                }
            }
        } else {
            self.history_utterances.clear();
        }
    }

    pub(crate) fn selected_history_text(&self) -> Option<String> {
        if self.history_utterances.is_empty() {
            return None;
        }
        let lines: Vec<String> = self
            .history_utterances
            .iter()
            .map(|u| format!("[{}] {}", format_timestamp_hms(&u.recorded_at), u.text))
            .collect();
        Some(lines.join("\n"))
    }

    pub(crate) fn elapsed_str(&self) -> String {
        format_elapsed(self.start.elapsed().as_secs())
    }
}

pub(crate) fn format_elapsed(secs: u64) -> String {
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_level_clamps_and_sanitizes_nan_inf() {
        let mut app = App::with_theme(None, None, 0);
        assert_eq!(app.level_history.len(), LEVEL_HISTORY_LEN);

        app.push_level(f64::NAN);
        assert_eq!(app.current_rms, 0.0);
        assert_eq!(*app.level_history.last().unwrap(), 0);

        app.push_level(f64::INFINITY);
        assert_eq!(app.current_rms, 0.0);
        assert_eq!(*app.level_history.last().unwrap(), 0);

        app.push_level(1.75);
        assert_eq!(app.current_rms, 1.0);
        assert_eq!(*app.level_history.last().unwrap(), 100);

        app.push_level(-0.5);
        assert_eq!(app.current_rms, 0.0);
        assert_eq!(*app.level_history.last().unwrap(), 0);

        app.push_level(0.42);
        assert!((app.current_rms - 0.42).abs() < 1e-9);
        assert_eq!(*app.level_history.last().unwrap(), 42);
        assert_eq!(app.level_history.len(), LEVEL_HISTORY_LEN);
    }

    #[test]
    fn push_utterance_counts_words_formats_ts_and_caps_history() {
        let mut app = App::with_theme(None, None, 0);
        app.push_utterance(
            "2026-05-01T14:32:01+00:00".to_string(),
            "hello café 日本語".to_string(),
        );
        assert_eq!(app.word_count, 3);
        assert_eq!(app.utt_count, 1);
        assert_eq!(app.utterances[0].timestamp, "14:32:01");
        assert_eq!(app.utterances[0].text, "hello café 日本語");

        app.push_utterance("🎤日本語テスト".to_string(), "one".to_string());
        assert_eq!(app.utterances[1].timestamp, "🎤日本語テスト");

        for i in 0..MAX_UTTERANCES + 25 {
            app.push_utterance("2026-05-01T00:00:00Z".to_string(), format!("utt {i}"));
        }
        assert_eq!(app.utterances.len(), MAX_UTTERANCES);
    }

    #[test]
    fn scroll_search_and_copy_helpers() {
        let mut app = App::with_theme(None, None, 0);
        app.push_utterance("2026-05-01T10:00:01Z".to_string(), "alpha first".to_string());
        app.push_utterance("2026-05-01T10:00:02Z".to_string(), "beta second".to_string());
        app.push_utterance("2026-05-01T10:00:03Z".to_string(), "alpha third".to_string());

        assert_eq!(app.focused_utterance_text().as_deref(), Some("alpha third"));
        app.scroll_up(1);
        assert_eq!(app.focused_utterance_text().as_deref(), Some("beta second"));
        app.scroll_to_top();
        assert_eq!(app.focused_utterance_text().as_deref(), Some("alpha first"));
        app.scroll_to_bottom();
        assert_eq!(app.focused_utterance_text().as_deref(), Some("alpha third"));

        // Search filter narrows utterances case-insensitively
        for ch in "ALPHA".chars() {
            app.push_search_char(ch);
        }
        assert_eq!(app.filtered_utterances().len(), 2);
        assert!(app.all_live_text().unwrap().contains("alpha first"));
        assert!(!app.all_live_text().unwrap().contains("beta"));

        // Non-matching utterance while scrolled back under search must NOT shift scroll_offset
        app.scroll_up(1);
        assert_eq!(app.scroll_offset, 1);
        assert_eq!(app.focused_utterance_text().as_deref(), Some("alpha first"));
        app.push_utterance("2026-05-01T10:00:04Z".to_string(), "gamma unrelated".to_string());
        assert_eq!(app.scroll_offset, 1);
        assert_eq!(app.focused_utterance_text().as_deref(), Some("alpha first"));

        // Matching utterance DOES shift scroll_offset to keep focus anchored
        app.push_utterance("2026-05-01T10:00:05Z".to_string(), "alpha fourth".to_string());
        assert_eq!(app.scroll_offset, 2);
        assert_eq!(app.focused_utterance_text().as_deref(), Some("alpha first"));
    }

    #[test]
    fn format_elapsed_hms() {
        assert_eq!(format_elapsed(0), "00:00:00");
        assert_eq!(format_elapsed(65), "00:01:05");
        assert_eq!(format_elapsed(3661), "01:01:01");
    }
}
