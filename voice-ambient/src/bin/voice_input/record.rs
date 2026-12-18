use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use crossbeam_channel::{bounded, RecvTimeoutError};
use rodio::buffer::SamplesBuffer;
use rodio::OutputStream;
use voice_ambient::audio::{
    append_downmixed_i16, find_pipewire_device, quiet_stderr, resolve_input_config, rms_i16,
    rms_to_percent, synthesize_beep, VAD_RMS_THRESHOLD,
};
use voice_ambient::text;

pub(crate) const MAX_RECORD_SECS: u64 = 65;
pub(crate) const BEEP_LOW_HZ: f32 = 480.0;
pub(crate) const BEEP_HIGH_HZ: f32 = 880.0;
pub(crate) const BEEP_DURATION_SECS: f32 = 0.15;
const BEEP_SAMPLE_RATE: u32 = 44_100;
const METER_TICK: Duration = Duration::from_millis(80);
const METER_BAR_WIDTH: usize = 12;
const STARTUP_GRACE_MS: u64 = 250;
const MIN_SPEECH_ARM_MS: u64 = 160;

#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordOptions {
    pub(crate) auto_stop: bool,
    pub(crate) silence_ms: u64,
}

/// Deterministic trailing-silence detector for hands-free push-to-talk.
/// Ignores the brief post-beep startup grace period and requires sustained
/// speech (`>= MIN_SPEECH_ARM_MS`) before arming, so a single mic-open pop or
/// beep echo cannot cause an immediate empty auto-stop.
#[derive(Debug, Clone)]
pub(crate) struct SilenceDetector {
    elapsed_ms: u64,
    speech_ms: u64,
    speech_seen: bool,
    silent_ms: u64,
    threshold: f64,
    silence_limit_ms: u64,
}

impl SilenceDetector {
    pub(crate) fn new(threshold: f64, silence_limit_ms: u64) -> Self {
        Self {
            elapsed_ms: 0,
            speech_ms: 0,
            speech_seen: false,
            silent_ms: 0,
            threshold: if threshold.is_finite() && threshold > 0.0 {
                threshold
            } else {
                f64::from(VAD_RMS_THRESHOLD)
            },
            silence_limit_ms: silence_limit_ms.max(100),
        }
    }

    pub(crate) fn speech_seen(&self) -> bool {
        self.speech_seen
    }

    /// Feeds one frame's normalized RMS and duration (ms). Returns `true` when
    /// recording should auto-stop due to trailing silence after speech.
    pub(crate) fn feed(&mut self, rms: f64, dt_ms: u64) -> bool {
        self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);
        if self.elapsed_ms <= STARTUP_GRACE_MS {
            return false;
        }
        let safe_rms = if rms.is_finite() { rms } else { 0.0 };
        if safe_rms >= self.threshold {
            self.speech_ms = self.speech_ms.saturating_add(dt_ms);
            if self.speech_ms >= MIN_SPEECH_ARM_MS {
                self.speech_seen = true;
            }
            self.silent_ms = 0;
            false
        } else if self.speech_seen {
            self.silent_ms = self.silent_ms.saturating_add(dt_ms);
            self.silent_ms >= self.silence_limit_ms
        } else {
            self.speech_ms = 0;
            false
        }
    }
}

/// Renders a compact single-line live VU meter for stderr TTY display (fits <= 60 cols).
pub(crate) fn format_vu_line(
    elapsed: Duration,
    rms: f64,
    auto_stop: bool,
    speech_seen: bool,
) -> String {
    let pct = usize::from(rms_to_percent(rms));
    let filled = (pct * METER_BAR_WIDTH) / 100;
    let bar = format!(
        "{}{}",
        "█".repeat(filled),
        "░".repeat(METER_BAR_WIDTH.saturating_sub(filled))
    );
    let secs = elapsed.as_secs_f64();
    let mins = (secs / 60.0).floor() as u64;
    let rem = secs - (mins as f64 * 60.0);
    let hint = if auto_stop {
        if speech_seen {
            "speaking · pause to stop"
        } else {
            "auto-stop · Enter"
        }
    } else {
        "Enter to stop"
    };
    format!("● REC {mins:02}:{rem:04.1} [{bar}] {hint}")
}

fn stderr_is_tty() -> bool {
    // SAFETY: `isatty` is always safe for a valid file descriptor.
    unsafe { libc::isatty(libc::STDERR_FILENO) == 1 }
}

fn stderr_tty_cols() -> usize {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    // SAFETY: valid `TIOCGWINSZ` ioctl on `STDERR_FILENO` with properly sized `winsize`.
    let rc = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut ws) };
    if rc == 0 && ws.ws_col > 4 {
        ws.ws_col as usize
    } else {
        60
    }
}

/// Captures mono `i16` samples from PipeWire (preferring 32 kHz mono, falling
/// back cleanly to stereo downmix or supported rates) until the user presses
/// Enter on `/dev/tty`, trailing silence triggers (`--auto-stop`), a fatal
/// stream error occurs, or [`MAX_RECORD_SECS`] elapses.
pub(crate) fn record_samples(opts: RecordOptions) -> Result<(Vec<i16>, u32), String> {
    let device = find_pipewire_device()?;
    let cap = resolve_input_config(&device);
    let sample_rate = cap.sample_rate;
    let channels = cap.channels;
    let max_captured_samples = (MAX_RECORD_SECS as usize + 5).saturating_mul(sample_rate as usize);
    let initial_cap = (sample_rate as usize).saturating_mul(5).min(512_000);
    let vu_window_samples = (sample_rate as usize / 10).max(160);

    let samples: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::with_capacity(initial_cap)));
    let samples_writer = samples.clone();
    let stream_err_msg: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stream_err_cb = stream_err_msg.clone();

    let (tx_stop, rx_stop) = bounded::<()>(2);
    let tx_err = tx_stop.clone();

    // Start the audio stream BEFORE opening `/dev/tty`.
    let stream = quiet_stderr(|| {
        device
            .build_input_stream(
                &cap.stream_config,
                move |data: &[i16], _| {
                    if let Ok(mut guard) = samples_writer.try_lock() {
                        append_downmixed_i16(&mut guard, data, channels, max_captured_samples);
                    }
                },
                move |e| {
                    eprintln!("\n[voice-input] stream error: {e}");
                    if let Ok(mut slot) = stream_err_cb.lock() {
                        if slot.is_none() {
                            *slot = Some(e.to_string());
                        }
                    }
                    let _ = tx_err.try_send(());
                },
                None,
            )
            .map_err(|e| format!("failed to build input stream: {e}"))
    })?;
    quiet_stderr(|| {
        stream
            .play()
            .map_err(|e| format!("failed to start stream: {e}"))
    })?;

    let stop_flag = Arc::new(AtomicBool::new(false));

    // Enter-key listener: opens `/dev/tty` non-blocking and polls with a 50 ms
    // timeout so we can cancel and join it deterministically without ever
    // blocking on partial/non-newline input.
    let tx_enter = tx_stop.clone();
    let tty_stop = stop_flag.clone();
    let tty_handle = std::thread::spawn(move || {
        let Ok(tty) = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/tty")
        else {
            return;
        };
        let fd = tty.as_raw_fd();
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        while !tty_stop.load(Ordering::Acquire) {
            // SAFETY: valid single `pollfd` struct referencing open `fd`.
            let rc = unsafe { libc::poll(&mut pfd, 1, 50) };
            if rc > 0 {
                if (pfd.revents & libc::POLLIN) != 0 {
                    let mut buf = [0u8; 256];
                    // SAFETY: `fd` is open with `O_NONBLOCK`; bounded 256-byte read cannot block or OOM.
                    let _ = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                }
                let _ = tx_enter.try_send(());
                return;
            }
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return;
            }
        }
    });

    let start = Instant::now();
    let max_dur = Duration::from_secs(MAX_RECORD_SECS);
    let mut last_tick = start;
    let mut last_sample_len: usize = 0;
    let mut silence = SilenceDetector::new(f64::from(VAD_RMS_THRESHOLD) * 1.6, opts.silence_ms);
    let live_tty = stderr_is_tty();
    let mut stop_reason = "stopped";

    loop {
        match rx_stop.recv_timeout(METER_TICK) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                let dt_ms = now.saturating_duration_since(last_tick).as_millis() as u64;
                last_tick = now;

                let (rms, had_new_audio) = {
                    let guard = samples.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.len() > last_sample_len {
                        let start_idx = guard
                            .len()
                            .saturating_sub(vu_window_samples)
                            .max(last_sample_len);
                        let val = rms_i16(&guard[start_idx..]);
                        last_sample_len = guard.len();
                        (val, true)
                    } else {
                        (0.0, false)
                    }
                };

                if live_tty {
                    let cols = stderr_tty_cols().saturating_sub(1).max(20);
                    let raw_line = format_vu_line(
                        now.saturating_duration_since(start),
                        rms,
                        opts.auto_stop,
                        silence.speech_seen(),
                    );
                    let line = text::truncate_chars(&raw_line, cols);
                    let _ = write!(io::stderr(), "\r\x1b[2K{line}");
                    let _ = io::stderr().flush();
                }

                if opts.auto_stop && had_new_audio && silence.feed(rms, dt_ms) {
                    stop_reason = "silence detected";
                    break;
                }
                if now.saturating_duration_since(start) >= max_dur {
                    stop_reason = "max duration reached";
                    break;
                }
            }
        }
    }

    if live_tty {
        let _ = writeln!(io::stderr());
    }

    stop_flag.store(true, Ordering::Release);
    drop(stream);
    let _ = tty_handle.join();

    let captured = {
        let mut guard = samples.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };

    if captured.is_empty() {
        if let Some(err) = stream_err_msg.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return Err(format!("audio stream error: {err}"));
        }
    }

    let secs = captured.len() as f32 / sample_rate.max(1) as f32;
    eprintln!(
        "[voice-input] Captured {:.1}s ({} samples at {} Hz — {stop_reason})",
        secs,
        captured.len(),
        sample_rate
    );

    Ok((captured, sample_rate))
}

/// Plays a short sine-wave cue tone through the default output device.
pub(crate) fn play_beep(freq_hz: f32, duration_secs: f32) {
    let samples = synthesize_beep(freq_hz, duration_secs, BEEP_SAMPLE_RATE);
    if samples.is_empty() {
        return;
    }

    quiet_stderr(|| {
        if let Ok((_stream, handle)) = OutputStream::try_default() {
            if let Ok(sink) = rodio::Sink::try_new(&handle) {
                sink.append(SamplesBuffer::new(1, BEEP_SAMPLE_RATE, samples));
                sink.sleep_until_end();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_detector_waits_for_speech_then_triggers_after_limit() {
        let mut det = SilenceDetector::new(0.01, 1000);
        // Transient pop during startup grace period must NOT arm detector
        assert!(!det.feed(0.5, 100));
        assert!(!det.feed(0.5, 100));
        assert!(!det.speech_seen());

        // Leading silence before any speech must NOT trigger auto-stop
        for _ in 0..30 {
            assert!(!det.feed(0.0, 100));
            assert!(!det.speech_seen());
        }
        // Single short click (< MIN_SPEECH_ARM_MS) followed by silence must NOT arm
        assert!(!det.feed(0.05, 80));
        assert!(!det.speech_seen());
        assert!(!det.feed(0.0, 100));
        assert!(!det.speech_seen());

        // Sustained speech (>= MIN_SPEECH_ARM_MS) arms detector
        assert!(!det.feed(0.05, 80));
        assert!(!det.feed(0.05, 80));
        assert!(det.speech_seen());

        // Short pause does not trigger; renewed speech resets counter
        assert!(!det.feed(0.001, 500));
        assert!(!det.feed(0.04, 100));
        assert!(!det.feed(0.001, 600));
        assert!(!det.feed(0.001, 300));
        // Hitting >= 1000 ms trailing silence triggers
        assert!(det.feed(0.001, 100));
    }

    #[test]
    fn silence_detector_handles_nan_and_inf() {
        let mut det = SilenceDetector::new(f64::NAN, 500);
        assert!(!det.feed(f64::NAN, 300));
        assert!(!det.feed(f64::INFINITY, 300));
        assert!(!det.speech_seen());
    }

    #[test]
    fn format_vu_line_renders_meter_and_timer_within_64_cols() {
        let line = format_vu_line(Duration::from_millis(4200), 0.5, true, true);
        assert!(line.contains("00:04.2"));
        assert!(line.contains('█'));
        assert!(line.contains('░'));
        assert!(line.contains("pause to stop"));
        assert!(line.chars().count() < 64, "VU line must fit 64-col xterm: {line}");

        let idle = format_vu_line(Duration::from_millis(4200), 0.0, true, false);
        assert!(idle.chars().count() < 64, "idle VU line must fit 64-col xterm: {idle}");
    }
}
