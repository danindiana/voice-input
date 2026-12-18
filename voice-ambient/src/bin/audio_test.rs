/// Validates that cpal can capture from the UC03 USB headset (preferring 32 kHz mono).
/// Usage: audio-test [device-substring] [seconds] [output-wav]
/// Defaults: device="pipewire", seconds=5, output in $XDG_RUNTIME_DIR or ~/.local/share/voice-input/
use std::io::BufWriter;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use voice_ambient::audio::{
    append_downmixed_i16, quiet_stderr, resolve_input_config, rms_i16, PIPEWIRE_DEVICE,
};
use voice_ambient::text;

const DEFAULT_CAPTURE_SECS: u64 = 5;
const MIN_CAPTURE_SECS: u64 = 1;
const MAX_CAPTURE_SECS: u64 = 60;

#[derive(Debug, PartialEq, Eq)]
struct Config {
    device_hint: String,
    capture_secs: u64,
    out_path: PathBuf,
}

fn current_uid() -> u32 {
    // SAFETY: `getuid` is always safe and has no preconditions.
    unsafe { libc::getuid() }
}

fn default_out_path() -> PathBuf {
    let pid = std::process::id();
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(runtime_dir).join(format!("voice-cpal-test-{pid}.wav"));
    }
    if let Some(home) = text::home_dir() {
        let dir = home.join(".local/share/voice-input");
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir);
        return dir.join(format!("voice-cpal-test-{pid}.wav"));
    }
    std::env::temp_dir().join(format!("voice-cpal-test-{}-{pid}.wav", current_uid()))
}

fn parse_args(args: &[String]) -> Result<Option<Config>, String> {
    if args.iter().skip(1).any(|a| a == "-h" || a == "--help") {
        return Ok(None);
    }
    let device_hint = args
        .get(1)
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| PIPEWIRE_DEVICE.to_string());

    let capture_secs = match args.get(2) {
        Some(raw) => {
            let secs: u64 = raw.parse().map_err(|_| {
                format!(
                    "invalid duration '{raw}': expected integer seconds ({MIN_CAPTURE_SECS}..={MAX_CAPTURE_SECS})"
                )
            })?;
            if !(MIN_CAPTURE_SECS..=MAX_CAPTURE_SECS).contains(&secs) {
                return Err(format!(
                    "duration {secs}s out of range ({MIN_CAPTURE_SECS}..={MAX_CAPTURE_SECS}s)"
                ));
            }
            secs
        }
        None => DEFAULT_CAPTURE_SECS,
    };

    let out_path = match args.get(3) {
        Some(p) if p.trim().is_empty() || p.contains('\0') => {
            return Err("invalid output path".to_string());
        }
        Some(p) => PathBuf::from(p),
        None => default_out_path(),
    };

    Ok(Some(Config {
        device_hint,
        capture_secs,
        out_path,
    }))
}

fn open_wav_output(out_path: &Path) -> Result<std::fs::File, String> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!("can't create output dir '{}': {e}", parent.display())
            })?;
        }
    }
    // Reject symlinks, FIFOs, and directories before opening so a pre-placed
    // FIFO in /tmp cannot block open() indefinitely.
    if let Ok(meta) = std::fs::symlink_metadata(out_path) {
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(format!(
                "refusing to overwrite non-regular file '{}'",
                out_path.display()
            ));
        }
        if meta.uid() != current_uid() {
            return Err(format!(
                "refusing to overwrite file '{}' owned by another user",
                out_path.display()
            ));
        }
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(out_path)
        .map_err(|e| format!("can't create output file '{}': {e}", out_path.display()))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("can't stat output file '{}': {e}", out_path.display()))?;
    if !meta.is_file() || meta.uid() != current_uid() {
        return Err(format!(
            "output path '{}' is not a regular file owned by current user",
            out_path.display()
        ));
    }
    Ok(file)
}

fn die(msg: &str) -> ! {
    eprintln!("[audio-test] Error: {msg}");
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cfg = match parse_args(&args) {
        Ok(Some(c)) => c,
        Ok(None) => {
            println!(
                "Usage: audio-test [device-substring] [seconds ({MIN_CAPTURE_SECS}..={MAX_CAPTURE_SECS})] [output-wav]"
            );
            return;
        }
        Err(e) => die(&e),
    };

    // Open and validate output WAV path BEFORE spending up to 60 s recording.
    let out_file = open_wav_output(&cfg.out_path).unwrap_or_else(|e| die(&e));

    let host = cpal::default_host();
    eprintln!("Host: {}", host.id().name());

    let devices: Vec<_> = quiet_stderr(|| {
        host.input_devices()
            .map(|iter| iter.collect())
            .map_err(|e| format!("can't enumerate input devices: {e}"))
    })
    .unwrap_or_else(|e| die(&e));

    eprintln!("--- Input devices ({}) ---", devices.len());
    for d in &devices {
        let name = d.name().unwrap_or_else(|_| "<unknown>".into());
        eprintln!("  {name}");
        if let Ok(configs) = quiet_stderr(|| d.supported_input_configs()) {
            for c in configs {
                eprintln!(
                    "    ch={} fmt={:?} rate={}-{}",
                    c.channels(),
                    c.sample_format(),
                    c.min_sample_rate().0,
                    c.max_sample_rate().0,
                );
            }
        }
    }
    eprintln!("---");

    let hint_lower = cfg.device_hint.to_lowercase();
    let device = devices
        .into_iter()
        .find(|d| {
            d.name()
                .map(|n| n.to_lowercase().contains(&hint_lower))
                .unwrap_or(false)
        })
        .unwrap_or_else(|| die(&format!("No device matching '{}'", cfg.device_hint)));

    let chosen_name = device.name().unwrap_or_else(|_| "<unknown>".into());
    eprintln!("Selected: {chosen_name}");

    let cap = resolve_input_config(&device);
    let sample_rate = cap.sample_rate;
    let channels = cap.channels;
    let max_samples = (cfg.capture_secs as usize + 2).saturating_mul(sample_rate as usize);

    let samples: Arc<Mutex<Vec<i16>>> =
        Arc::new(Mutex::new(Vec::with_capacity(max_samples.min(512_000))));
    let samples_writer = samples.clone();

    let stream = quiet_stderr(|| {
        device
            .build_input_stream(
                &cap.stream_config,
                move |data: &[i16], _| {
                    if let Ok(mut guard) = samples_writer.try_lock() {
                        append_downmixed_i16(&mut guard, data, channels, max_samples);
                    }
                },
                |e| eprintln!("stream error: {e}"),
                None,
            )
            .map_err(|e| format!("failed to build input stream: {e}"))
    })
    .unwrap_or_else(|e| die(&e));

    eprintln!(
        "Recording {} s at {} Hz ({}ch -> mono) from '{chosen_name}'…",
        cfg.capture_secs, sample_rate, channels
    );
    quiet_stderr(|| {
        stream
            .play()
            .map_err(|e| format!("failed to start stream: {e}"))
    })
    .unwrap_or_else(|e| die(&e));
    std::thread::sleep(Duration::from_secs(cfg.capture_secs));
    drop(stream);

    let captured = samples.lock().unwrap_or_else(|e| e.into_inner());
    eprintln!(
        "Captured {} samples ({:.2} s)",
        captured.len(),
        captured.len() as f32 / sample_rate.max(1) as f32
    );

    let mut writer = hound::WavWriter::new(
        BufWriter::new(out_file),
        hound::WavSpec {
            channels: 1,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap_or_else(|e| die(&format!("can't create WavWriter: {e}")));

    for &s in captured.iter() {
        writer
            .write_sample(s)
            .unwrap_or_else(|e| die(&format!("write_sample failed: {e}")));
    }
    writer
        .finalize()
        .unwrap_or_else(|e| die(&format!("finalize failed: {e}")));

    let rms = rms_i16(&captured);
    eprintln!("RMS level: {:.4} (should be >0.01 when speaking)", rms);
    eprintln!("WAV written to {}", cfg.out_path.display());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    fn sv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_args_validates_duration_and_help() {
        assert_eq!(parse_args(&sv(&["audio-test", "--help"])).unwrap(), None);
        assert_eq!(parse_args(&sv(&["audio-test", "-h"])).unwrap(), None);

        let def = parse_args(&sv(&["audio-test"])).unwrap().unwrap();
        assert_eq!(def.device_hint, PIPEWIRE_DEVICE);
        assert_eq!(def.capture_secs, DEFAULT_CAPTURE_SECS);

        let custom = parse_args(&sv(&["audio-test", "uc03", "10", "/tmp/out.wav"]))
            .unwrap()
            .unwrap();
        assert_eq!(custom.device_hint, "uc03");
        assert_eq!(custom.capture_secs, 10);
        assert_eq!(custom.out_path, PathBuf::from("/tmp/out.wav"));

        assert!(parse_args(&sv(&["audio-test", "pipewire", "0"])).is_err());
        assert!(parse_args(&sv(&["audio-test", "pipewire", "61"])).is_err());
        assert!(parse_args(&sv(&["audio-test", "pipewire", "999999999"])).is_err());
        assert!(parse_args(&sv(&["audio-test", "pipewire", "abc"])).is_err());
    }

    #[test]
    fn open_wav_output_rejects_fifo_and_dir() {
        let dir = std::env::temp_dir().join(format!(
            "voice-audio-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        assert!(open_wav_output(&dir).is_err());

        let fifo = dir.join("evil.fifo");
        let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(open_wav_output(&fifo).is_err());

        let ok_file = dir.join("ok.wav");
        assert!(open_wav_output(&ok_file).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
