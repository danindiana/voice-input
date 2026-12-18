use std::path::Path;

use cpal::traits::{DeviceTrait, HostTrait};
use voice_ambient::audio::{quiet_stderr, PIPEWIRE_DEVICE};
use voice_ambient::process;
use voice_ambient::whisper_infer;

use crate::state::{CheckResult, CheckStatus};

pub(crate) fn run_checks() -> Vec<CheckResult> {
    vec![
        check_gpu(),
        check_whisper_model(),
        check_audio_device(),
        check_binary("voice-input", "voice-input binary"),
        check_binary("voice-ambient", "voice-ambient binary"),
    ]
}

fn check_gpu() -> CheckResult {
    let (status, detail) = if whisper_infer::gpu::force_cpu_from_env() {
        (
            CheckStatus::Warn,
            "WHISPER_NO_GPU set — forced CPU mode".to_string(),
        )
    } else if let Some(names) = whisper_infer::gpu::query_gpu_names() {
        (CheckStatus::Pass, names.join(", "))
    } else if Path::new("/dev/nvidia0").exists() {
        (
            CheckStatus::Warn,
            "/dev/nvidia0 present (nvidia-smi unavailable)".to_string(),
        )
    } else {
        (
            CheckStatus::Warn,
            "no GPU — whisper-rs will fall back to CPU".to_string(),
        )
    };
    CheckResult {
        label: "GPU / CUDA",
        status,
        detail,
    }
}

fn check_whisper_model() -> CheckResult {
    let requested = match std::env::var("VOICE_WHISPER_MODEL") {
        Ok(v) if !v.is_empty() => match whisper_infer::validate_model_name(&v) {
            Ok(_) => v,
            Err(e) => {
                return CheckResult {
                    label: "Whisper model",
                    status: CheckStatus::Fail,
                    detail: format!("invalid VOICE_WHISPER_MODEL: {e}"),
                };
            }
        },
        _ => "large-v3".to_string(),
    };

    let path = whisper_infer::default_model_path(&requested);
    let (status, detail) = if path.is_file() {
        (CheckStatus::Pass, path.display().to_string())
    } else {
        let fallback = whisper_infer::fallback_chain_from(&requested)
            .into_iter()
            .filter(|&m| m != requested)
            .map(whisper_infer::default_model_path)
            .find(|p| p.is_file());
        match fallback {
            Some(fb) => (
                CheckStatus::Warn,
                format!("{} missing; fallback found: {}", requested, fb.display()),
            ),
            None => (CheckStatus::Fail, format!("not found: {}", path.display())),
        }
    };
    CheckResult {
        label: "Whisper model",
        status,
        detail,
    }
}

fn check_audio_device() -> CheckResult {
    use std::panic::AssertUnwindSafe;

    // Wrapped in catch_unwind so a cpal/ALSA panic never crashes the wizard.
    let found: Option<String> = std::panic::catch_unwind(AssertUnwindSafe(|| {
        quiet_stderr(|| {
            let host = cpal::default_host();
            let devs: Vec<_> = host
                .input_devices()
                .ok()
                .map(|iter| iter.collect())
                .unwrap_or_default();
            // Match exact `"pipewire"` (matching audio::find_pipewire_device).
            devs.iter()
                .find_map(|d| d.name().ok().filter(|n| n == PIPEWIRE_DEVICE))
        })
    }))
    .unwrap_or(None);

    let (status, detail) = if let Some(name) = found {
        (CheckStatus::Pass, format!("found: \"{name}\""))
    } else {
        let any = std::panic::catch_unwind(AssertUnwindSafe(|| {
            quiet_stderr(|| cpal::default_host().default_input_device().is_some())
        }))
        .unwrap_or(false);
        if any {
            (
                CheckStatus::Warn,
                "pipewire not found; will use default input device".to_string(),
            )
        } else {
            (
                CheckStatus::Warn,
                "could not enumerate audio devices (check PipeWire/ALSA)".to_string(),
            )
        }
    };
    CheckResult {
        label: "Audio device",
        status,
        detail,
    }
}

fn check_binary(name: &str, label: &'static str) -> CheckResult {
    let (status, detail) = match process::find_binary_path(name) {
        Some(p) => (CheckStatus::Pass, p.display().to_string()),
        None => (CheckStatus::Warn, format!("{name} not found in PATH")),
    };
    CheckResult {
        label,
        status,
        detail,
    }
}
