use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use crossbeam_channel::bounded;
use rodio::buffer::SamplesBuffer;
use rodio::OutputStream;
use voice_ambient::audio::{
    append_downmixed_i16, find_pipewire_device, quiet_stderr, resolve_input_config, synthesize_beep,
};

pub(crate) const MAX_RECORD_SECS: u64 = 65;
pub(crate) const BEEP_LOW_HZ: f32 = 480.0;
pub(crate) const BEEP_HIGH_HZ: f32 = 880.0;
pub(crate) const BEEP_DURATION_SECS: f32 = 0.15;
const BEEP_SAMPLE_RATE: u32 = 44_100;

/// Captures mono `i16` samples from PipeWire (preferring 32 kHz mono, falling
/// back cleanly to stereo downmix or supported rates) until the user presses
/// Enter on `/dev/tty`, a fatal stream error occurs, or [`MAX_RECORD_SECS`] elapses.
///
/// The `/dev/tty` listener uses `poll(2)` with a stop flag and is joined before
/// returning so it can never remain active and steal keystrokes typed by `enigo`
/// after a timeout.
pub(crate) fn record_samples() -> Result<(Vec<i16>, u32), String> {
    let device = find_pipewire_device()?;
    let cap = resolve_input_config(&device);
    let sample_rate = cap.sample_rate;
    let channels = cap.channels;
    let max_captured_samples = (MAX_RECORD_SECS as usize + 5).saturating_mul(sample_rate as usize);
    let initial_cap = (sample_rate as usize).saturating_mul(5).min(512_000);

    let samples: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::with_capacity(initial_cap)));
    let samples_writer = samples.clone();
    let stream_err_msg: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stream_err_cb = stream_err_msg.clone();

    let (tx_stop, rx_stop) = bounded::<()>(2);
    let tx_err = tx_stop.clone();

    // Start the audio stream BEFORE opening `/dev/tty` or starting timer threads.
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
                    eprintln!("[voice-input] stream error: {e}");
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

    // Timer thread (exits early when stop_flag is set)
    let tx_timer = tx_stop.clone();
    let timer_stop = stop_flag.clone();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(MAX_RECORD_SECS);
        while !timer_stop.load(Ordering::Acquire) {
            let now = std::time::Instant::now();
            if now >= deadline {
                let _ = tx_timer.try_send(());
                return;
            }
            let rem = deadline.saturating_duration_since(now);
            std::thread::sleep(rem.min(Duration::from_millis(100)));
        }
    });

    // Enter-key listener: polls `/dev/tty` with a 50 ms timeout so we can cancel
    // and join it cleanly on timer expiry or stream error.
    let tx_enter = tx_stop.clone();
    let tty_stop = stop_flag.clone();
    let tty_handle = std::thread::spawn(move || {
        let Ok(tty) = fs::File::open("/dev/tty") else {
            return;
        };
        let fd = tty.as_raw_fd();
        let mut reader = BufReader::new(tty);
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
                    let mut line = String::new();
                    let _ = reader.read_line(&mut line);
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

    let _ = rx_stop.recv();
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
        "[voice-input] Captured {:.1}s ({} samples at {} Hz)",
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
