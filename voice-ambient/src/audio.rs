use std::cell::Cell;
use std::io::{self, Write};
use std::sync::Mutex;

use cpal::traits::{DeviceTrait, HostTrait};

/// Native capture sample rate for the UC03 USB headset via PipeWire (32 kHz mono).
pub const SAMPLE_RATE: u32 = 32_000;

/// PipeWire ALSA virtual capture device name.
pub const PIPEWIRE_DEVICE: &str = "pipewire";

/// Chunks below this RMS energy level are treated as silent and skipped.
pub const VAD_RMS_THRESHOLD: f32 = 0.005;

/// Maximum synthesized beep buffer length (10 s at 48 kHz) to prevent OOM on extreme inputs.
pub const MAX_BEEP_SAMPLES: usize = 480_000;

/// Process-wide lock serializing mutations to process-global fd 2 (`STDERR_FILENO`).
static STDERR_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    /// Tracks re-entrant `quiet_stderr` nesting on the current thread so nested
    /// calls neither deadlock on `STDERR_LOCK` nor double-redirect fd 2.
    static QUIET_DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct DepthGuard;

impl Drop for DepthGuard {
    fn drop(&mut self) {
        QUIET_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Retries `dup2` if interrupted by a signal (`EINTR`).
unsafe fn retry_dup2(oldfd: libc::c_int, newfd: libc::c_int) -> libc::c_int {
    loop {
        let rc = libc::dup2(oldfd, newfd);
        if rc >= 0 {
            return rc;
        }
        if io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return rc;
        }
    }
}

/// RAII guard that flushes C streams and restores stderr (fd 2) when dropped,
/// even on panic.
struct StderrRestorer(libc::c_int);

impl Drop for StderrRestorer {
    fn drop(&mut self) {
        // SAFETY: `self.0` was validated >= 3 from `fcntl(STDERR_FILENO, F_DUPFD_CLOEXEC, 3)`.
        // Flush C stdio streams while fd 2 still points at `/dev/null` so buffered C/ALSA/
        // whisper.cpp stderr lines cannot leak after restoration.
        unsafe {
            libc::fflush(std::ptr::null_mut());
            let _ = retry_dup2(self.0, libc::STDERR_FILENO);
            libc::close(self.0);
        }
    }
}

/// Temporarily redirects stderr (fd 2) to `/dev/null` for the duration of `f`.
/// Thread-safe, re-entrant on the same thread, close-on-exec safe, and
/// restores stderr automatically on return or panic.
pub fn quiet_stderr<F: FnOnce() -> T, T>(f: F) -> T {
    let nested = QUIET_DEPTH.with(|d| {
        let cur = d.get();
        if cur > 0 {
            d.set(cur + 1);
            true
        } else {
            false
        }
    });
    if nested {
        let _depth = DepthGuard;
        return f();
    }

    // Hold process-wide lock until AFTER `StderrRestorer` has restored fd 2.
    // Rust drops locals in reverse declaration order: `_guard`, `_depth`, `_lock`.
    let _lock = STDERR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    QUIET_DEPTH.with(|d| d.set(1));
    let _depth = DepthGuard;

    let _ = io::stderr().flush();

    // SAFETY: POSIX fd calls; `saved` is duplicated with `F_DUPFD_CLOEXEC` (>= 3)
    // BEFORE opening `/dev/null` so closed-stderr edge cases never collide with fd 2,
    // and `_guard` guarantees restoration on scope exit or unwind.
    unsafe {
        libc::fflush(std::ptr::null_mut());
        let saved = libc::fcntl(libc::STDERR_FILENO, libc::F_DUPFD_CLOEXEC, 3);
        if saved < 0 {
            return f();
        }
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        if null < 0 {
            libc::close(saved);
            return f();
        }
        let _guard = StderrRestorer(saved);
        if null != libc::STDERR_FILENO {
            let _ = retry_dup2(null, libc::STDERR_FILENO);
            libc::close(null);
        }
        let out = f();
        let _ = io::stderr().flush();
        out
    }
}

/// Finds the PipeWire ALSA virtual capture device, falling back to the system
/// default input device. Returns an error if no input device is available.
pub fn find_pipewire_device() -> Result<cpal::Device, String> {
    quiet_stderr(|| {
        let host = cpal::default_host();
        if let Ok(mut devices) = host.input_devices() {
            if let Some(pw) = devices.find(|d| {
                d.name().map(|n| n == PIPEWIRE_DEVICE).unwrap_or(false)
            }) {
                return Ok(pw);
            }
        }
        host.default_input_device()
            .ok_or_else(|| "no PipeWire or default input audio device found".to_string())
    })
}

/// Negotiated capture stream configuration and its actual sample rate & channel count.
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub stream_config: cpal::StreamConfig,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Resolves an `I16` capture configuration for `device`, preferring mono at
/// `SAMPLE_RATE` (32 kHz — native for UC03/PipeWire), then mono at standard
/// rates (`16_000`, `48_000`, `44_100`), and finally stereo (`channels == 2`)
/// for hardware devices that do not expose a mono `I16` mode.
pub fn resolve_input_config(device: &cpal::Device) -> CaptureConfig {
    let (channels, sample_rate) = choose_i16_config(device).unwrap_or((1, SAMPLE_RATE));
    CaptureConfig {
        stream_config: cpal::StreamConfig {
            channels,
            sample_rate: cpal::SampleRate(sample_rate),
            buffer_size: cpal::BufferSize::Default,
        },
        sample_rate,
        channels,
    }
}

/// Backwards-compatible helper returning `(StreamConfig, sample_rate)` (prefers mono).
pub fn resolve_mono_input_config(device: &cpal::Device) -> (cpal::StreamConfig, u32) {
    let cap = resolve_input_config(device);
    (cap.stream_config, cap.sample_rate)
}

/// Appends mono `i16` samples from interleaved `data` (1-channel passthrough or
/// multi-channel average downmix) into `dst`, never exceeding `max_len`.
pub fn append_downmixed_i16(dst: &mut Vec<i16>, data: &[i16], channels: u16, max_len: usize) {
    if dst.len() >= max_len || data.is_empty() {
        return;
    }
    let ch = usize::from(channels.max(1));
    let room = max_len - dst.len();
    if ch == 1 {
        let take = data.len().min(room);
        dst.extend_from_slice(&data[..take]);
        return;
    }
    for frame in data.chunks_exact(ch).take(room) {
        let sum: i64 = frame.iter().map(|&s| i64::from(s)).sum();
        let avg = (sum / ch as i64).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        dst.push(avg);
    }
}

fn choose_i16_config(device: &cpal::Device) -> Option<(u16, u32)> {
    let configs: Vec<_> = quiet_stderr(|| {
        device
            .supported_input_configs()
            .ok()
            .map(|iter| iter.collect())
            .unwrap_or_default()
    });

    if configs.is_empty() {
        return Some((1, SAMPLE_RATE));
    }

    let i16_configs: Vec<_> = configs
        .iter()
        .filter(|c| c.sample_format() == cpal::SampleFormat::I16)
        .collect();
    let pool: Vec<_> = if i16_configs.is_empty() {
        configs.iter().collect()
    } else {
        i16_configs
    };

    // Prefer mono first, then stereo (downmixed in capture callback).
    for channels in [1u16, 2u16] {
        for candidate in [SAMPLE_RATE, 16_000, 48_000, 44_100] {
            let supported = pool.iter().any(|c| {
                c.channels() == channels
                    && c.min_sample_rate().0 <= candidate
                    && candidate <= c.max_sample_rate().0
            });
            if supported {
                return Some((channels, candidate));
            }
        }
    }

    if let Ok(def) = quiet_stderr(|| device.default_input_config()) {
        if def.sample_format() == cpal::SampleFormat::I16 && matches!(def.channels(), 1 | 2) {
            return Some((def.channels(), def.sample_rate().0));
        }
    }

    pool.iter()
        .find(|c| matches!(c.channels(), 1 | 2))
        .map(|c| (c.channels(), c.min_sample_rate().0))
}

/// Computes normalized RMS energy in `[0.0, 1.0]` for 16-bit PCM samples.
/// Returns `0.0` for empty slices.
pub fn rms_i16(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| f64::from(s).powi(2)).sum();
    let rms = (sum_sq / samples.len() as f64).sqrt() / 32_768.0;
    if rms.is_finite() {
        rms.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Computes RMS energy for f32 audio samples using an f64 accumulator.
/// Returns `None` if `samples` is empty or contains any non-finite (`NaN`/`Inf`) value.
pub fn rms_f32(samples: &[f32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let mut sum_sq = 0.0f64;
    for &s in samples {
        if !s.is_finite() {
            return None;
        }
        let v = f64::from(s);
        sum_sq += v * v;
    }
    if !sum_sq.is_finite() {
        return None;
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    rms.is_finite().then_some(rms)
}

/// Returns `true` if `samples` is non-empty, contains only finite values, and
/// its RMS energy meets or exceeds `threshold`.
pub fn passes_vad(samples: &[f32], threshold: f32) -> bool {
    if !threshold.is_finite() || threshold < 0.0 {
        return false;
    }
    rms_f32(samples).is_some_and(|rms| rms >= threshold)
}

/// Converts a normalized RMS value in `[0.0, 1.0]` to an integer percentage `0..=100`.
/// Non-finite or negative values map to `0`.
pub fn rms_to_percent(rms: f64) -> u16 {
    if !rms.is_finite() || rms <= 0.0 {
        return 0;
    }
    (rms.clamp(0.0, 1.0) * 100.0).round() as u16
}

/// Synthesizes a mono sine-wave beep with a 10 ms linear fade-in/fade-out envelope.
/// Returns an empty `Vec` for non-positive, non-finite, or excessively long parameters.
pub fn synthesize_beep(freq_hz: f32, duration_secs: f32, sample_rate: u32) -> Vec<f32> {
    if sample_rate == 0
        || !freq_hz.is_finite()
        || freq_hz <= 0.0
        || !duration_secs.is_finite()
        || duration_secs <= 0.0
    {
        return Vec::new();
    }
    let raw_len = f64::from(sample_rate) * f64::from(duration_secs);
    if !raw_len.is_finite() || raw_len <= 0.0 || raw_len > MAX_BEEP_SAMPLES as f64 {
        return Vec::new();
    }
    let n = raw_len.round() as usize;
    if n == 0 || n > MAX_BEEP_SAMPLES {
        return Vec::new();
    }
    let fade = ((f64::from(sample_rate) * 0.01) as usize).min(n / 2);
    let freq_over_sr = f64::from(freq_hz) / f64::from(sample_rate);

    (0..n)
        .map(|i| {
            let cycles = (freq_over_sr * i as f64).fract();
            let envelope = if fade == 0 {
                1.0
            } else if i < fade {
                i as f32 / fade as f32
            } else if i >= n - fade {
                (n - 1 - i) as f32 / fade as f32
            } else {
                1.0
            };
            let sample = (std::f64::consts::TAU * cycles).sin() as f32 * 0.4 * envelope;
            if sample.is_finite() { sample } else { 0.0 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_i16_edge_cases() {
        assert_eq!(rms_i16(&[]), 0.0);
        assert_eq!(rms_i16(&[0, 0, 0]), 0.0);
        assert!((rms_i16(&[i16::MIN, i16::MIN]) - 1.0).abs() < 1e-9);
        assert!((rms_i16(&[16384; 100]) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn rms_f32_handles_empty_silence_signal_and_non_finite() {
        assert_eq!(rms_f32(&[]), None);
        assert_eq!(rms_f32(&[0.0, 0.0, 0.0]), Some(0.0));
        assert!((rms_f32(&[0.5, -0.5, 0.5, -0.5]).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(rms_f32(&[0.5, f32::NAN, 0.5]), None);
        assert_eq!(rms_f32(&[0.5, f32::INFINITY]), None);
        assert_eq!(rms_f32(&[f32::NEG_INFINITY]), None);
    }

    #[test]
    fn vad_rejects_silence_empty_and_nan_inf() {
        assert!(!passes_vad(&[], VAD_RMS_THRESHOLD));
        assert!(!passes_vad(&[0.0; 1000], VAD_RMS_THRESHOLD));
        assert!(!passes_vad(&[0.001; 1000], VAD_RMS_THRESHOLD));
        assert!(!passes_vad(&[f32::NAN; 10], VAD_RMS_THRESHOLD));
        assert!(!passes_vad(&[0.5, f32::NAN, 0.5], VAD_RMS_THRESHOLD));
        assert!(!passes_vad(&[0.5, f32::INFINITY], VAD_RMS_THRESHOLD));
        assert!(!passes_vad(&[0.5; 10], f32::NAN));
        assert!(!passes_vad(&[0.5; 10], -0.1));
        assert!(passes_vad(&[0.005; 100], VAD_RMS_THRESHOLD));
        assert!(passes_vad(&[0.2; 100], VAD_RMS_THRESHOLD));
    }

    #[test]
    fn rms_to_percent_clamps_and_handles_non_finite() {
        assert_eq!(rms_to_percent(0.0), 0);
        assert_eq!(rms_to_percent(-0.5), 0);
        assert_eq!(rms_to_percent(f64::NAN), 0);
        assert_eq!(rms_to_percent(f64::INFINITY), 0);
        assert_eq!(rms_to_percent(f64::NEG_INFINITY), 0);
        assert_eq!(rms_to_percent(0.5), 50);
        assert_eq!(rms_to_percent(1.0), 100);
        assert_eq!(rms_to_percent(2.5), 100);
    }

    #[test]
    fn synthesize_beep_handles_normal_and_tiny_durations() {
        let beep = synthesize_beep(480.0, 0.15, 44_100);
        assert_eq!(beep.len(), 6615);
        assert!(beep.iter().all(|s| s.is_finite() && s.abs() <= 0.4001));
        assert_eq!(beep[0], 0.0);
        assert_eq!(*beep.last().unwrap(), 0.0);

        let tiny = synthesize_beep(880.0, 0.001, 44_100);
        assert_eq!(tiny.len(), 44);
        assert!(tiny.iter().all(|s| s.is_finite()));

        let one = synthesize_beep(440.0, 1.0 / 44_100.0, 44_100);
        assert_eq!(one.len(), 1);
        assert!(one[0].is_finite());

        assert!(synthesize_beep(0.0, 0.1, 44_100).is_empty());
        assert!(synthesize_beep(-440.0, 0.1, 44_100).is_empty());
        assert!(synthesize_beep(f32::NAN, 0.1, 44_100).is_empty());
        assert!(synthesize_beep(440.0, 0.0, 44_100).is_empty());
        assert!(synthesize_beep(440.0, -1.0, 44_100).is_empty());
        assert!(synthesize_beep(440.0, 0.1, 0).is_empty());
    }

    #[test]
    fn synthesize_beep_rejects_oom_durations_and_never_emits_nan_on_extreme_freq() {
        assert!(synthesize_beep(440.0, f32::MAX, 44_100).is_empty());
        assert!(synthesize_beep(440.0, 1e9, 44_100).is_empty());
        assert!(synthesize_beep(440.0, 60.0, 44_100).is_empty());
        assert!(synthesize_beep(440.0, f32::INFINITY, 44_100).is_empty());
        assert!(synthesize_beep(440.0, 1.0, u32::MAX).is_empty());

        let extreme_freq = synthesize_beep(f32::MAX, 0.01, 44_100);
        assert!(!extreme_freq.is_empty());
        assert!(extreme_freq.iter().all(|s| s.is_finite() && s.abs() <= 0.4001));
    }

    #[test]
    fn rms_handles_extreme_i16_and_f32_values() {
        assert!((rms_i16(&[i16::MIN]) - 1.0).abs() < 1e-9);
        assert!((rms_i16(&[i16::MIN, i16::MAX, i16::MIN, i16::MAX]) - 1.0).abs() < 1e-4);
        assert!(rms_f32(&[f32::MAX, f32::MAX]).is_some_and(|v| v.is_finite()));
        assert!(rms_f32(&[f32::MIN_POSITIVE]).is_some_and(|v| v.is_finite() && v > 0.0));
        assert_eq!(rms_f32(&[-0.0]), Some(0.0));
    }

    fn stderr_stat() -> Option<(u64, u64)> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::fstat(libc::STDERR_FILENO, &mut st) };
        if rc == 0 {
            Some((st.st_dev, st.st_ino))
        } else {
            None
        }
    }

    #[test]
    fn quiet_stderr_is_thread_safe_reentrant_and_panic_safe() {
        let before = stderr_stat();

        let nested_val = quiet_stderr(|| quiet_stderr(|| quiet_stderr(|| 42)));
        assert_eq!(nested_val, 42);
        assert_eq!(stderr_stat(), before);

        let res = std::panic::catch_unwind(|| {
            quiet_stderr(|| {
                panic!("simulated ALSA panic");
            });
        });
        assert!(res.is_err());
        assert_eq!(stderr_stat(), before);

        let handles: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..40 {
                        let _ = quiet_stderr(|| {
                            std::thread::yield_now();
                            1usize
                        });
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("worker thread must not panic");
        }
        assert_eq!(
            stderr_stat(),
            before,
            "stderr fd 2 must point to the original target after concurrent quiet_stderr calls"
        );
    }
}
