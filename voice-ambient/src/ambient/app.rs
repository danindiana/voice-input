use std::collections::VecDeque;
use std::time::Instant;

use voice_ambient::audio::rms_to_percent;
use voice_ambient::text::format_timestamp_hms;
use voice_ambient::theme::{self, Theme};

const LEVEL_HISTORY_LEN: usize = 100;
const MAX_UTTERANCES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusLevel {
    Ok,
    Warn,
    Err,
}

pub(crate) struct Utterance {
    pub(crate) timestamp: String,
    pub(crate) text: String,
    pub(crate) born: Instant,
}

pub(crate) enum Update {
    Status(StatusLevel, String),
    Level(f64),
    Utterance { ts: String, text: String },
    SavePath(Option<String>),
    DbDisabled,
    FatalError(String),
    Quit,
}

pub(crate) struct App {
    pub(crate) utterances: VecDeque<Utterance>,
    pub(crate) level_history: Vec<u64>, // 0..=100, fed to Sparkline
    pub(crate) current_rms: f64,
    pub(crate) status_level: StatusLevel,
    pub(crate) status_msg: String,
    pub(crate) fatal_error: bool,
    pub(crate) word_count: u64,
    pub(crate) utt_count: u64,
    pub(crate) start: Instant,
    pub(crate) blink: bool,
    pub(crate) last_blink: Instant,
    pub(crate) db_path: Option<String>,
    pub(crate) transcript_path: Option<String>,
    pub(crate) theme_idx: usize,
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
            fatal_error: false,
            word_count: 0,
            utt_count: 0,
            start: Instant::now(),
            blink: true,
            last_blink: Instant::now(),
            db_path,
            transcript_path,
            theme_idx: theme_idx % theme::THEMES.len(),
        }
    }

    pub(crate) fn theme(&self) -> &'static Theme {
        theme::theme_at(self.theme_idx)
    }

    pub(crate) fn set_status(&mut self, level: StatusLevel, msg: String) {
        self.status_level = level;
        self.status_msg = msg;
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

    pub(crate) fn push_utterance(&mut self, ts: String, text: String) {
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
    fn format_elapsed_hms() {
        assert_eq!(format_elapsed(0), "00:00:00");
        assert_eq!(format_elapsed(65), "00:01:05");
        assert_eq!(format_elapsed(3661), "01:01:01");
    }
}
