pub mod gpu;
pub mod model;
pub mod resample;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::audio::{passes_vad, quiet_stderr, SAMPLE_RATE, VAD_RMS_THRESHOLD};

pub use model::{
    default_model_path, estimate_vram_for_path, fallback_chain_from, format_bytes_human,
    installed_model_size, try_default_model_path, validate_language, validate_model_name,
    validate_model_path, vram_for_model, FALLBACK_CHAIN, MIN_VRAM_MB,
};
pub use resample::{resample_32k_to_16k, resample_to_16k, WHISPER_SAMPLE_RATE};

/// Loaded Whisper context paired with metadata describing which model and
/// backend (`GPU N` or `CPU`) actually succeeded.
pub struct LoadedModel {
    pub ctx: WhisperContext,
    pub model_label: String,
    pub backend: String,
}

fn load_context_inner(
    model_path: &str,
    params: WhisperContextParameters<'_>,
    quiet: bool,
) -> Result<WhisperContext, whisper_rs::WhisperError> {
    if quiet {
        quiet_stderr(|| WhisperContext::new_with_params(model_path, params))
    } else {
        WhisperContext::new_with_params(model_path, params)
    }
}

fn try_load_cpu_inner(
    model_path: &str,
    model_label: String,
    quiet: bool,
    log: &mut dyn FnMut(&str),
) -> Result<LoadedModel, String> {
    log("[whisper] loading on CPU");
    let mut p = WhisperContextParameters::default();
    p.use_gpu(false);
    let ctx = load_context_inner(model_path, p, quiet)
        .map_err(|e| format!("failed to load whisper model '{}' on CPU: {}", model_path, e))?;
    Ok(LoadedModel {
        ctx,
        model_label,
        backend: "CPU".to_string(),
    })
}

/// Shared GPU load loop used by both direct-path and fallback loaders.
fn try_load_on_gpus(
    model_path: &str,
    label: &str,
    needed_mb: u64,
    probed: &[(i32, Option<u64>)],
    quiet: bool,
    log: &mut dyn FnMut(&str),
) -> Option<(WhisperContext, i32)> {
    for &(dev, vram) in probed {
        match vram {
            Some(free) if free >= needed_mb => {
                log(&format!(
                    "[whisper] GPU {dev} has {free} MiB free (need {needed_mb} for {label})"
                ));
                let mut params = WhisperContextParameters::default();
                params.use_gpu(true);
                params.gpu_device(dev);
                match load_context_inner(model_path, params, quiet) {
                    Ok(ctx) => return Some((ctx, dev)),
                    Err(e) => {
                        log(&format!("[whisper] GPU {dev} failed for {label}: {e}"));
                    }
                }
            }
            Some(free) => log(&format!(
                "[whisper] GPU {dev} has {free} MiB free (need {needed_mb} for {label}), skipping"
            )),
            None => log(&format!(
                "[whisper] could not query VRAM for GPU {dev}, skipping"
            )),
        }
    }
    None
}

fn load_model_core(
    model_path: &str,
    quiet: bool,
    log: &mut dyn FnMut(&str),
) -> Result<LoadedModel, String> {
    let path = validate_model_path(model_path)?;
    let needed = estimate_vram_for_path(path);
    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(model_path)
        .to_string();

    if gpu::force_cpu_from_env() {
        log("[whisper] WHISPER_NO_GPU set — loading on CPU");
        return try_load_cpu_inner(model_path, label, quiet, log);
    }

    let candidates = gpu::gpu_candidates_from_env();
    let probed = gpu::probe_gpu_vram(&candidates);
    if let Some((ctx, dev)) =
        try_load_on_gpus(model_path, &label, needed, &probed, quiet, log)
    {
        log(&format!("[whisper] loaded on GPU device {dev}"));
        return Ok(LoadedModel {
            ctx,
            model_label: label,
            backend: format!("GPU {dev}"),
        });
    }

    log("[whisper] all GPU options exhausted — falling back to CPU");
    try_load_cpu_inner(model_path, label, quiet, log)
}

fn load_model_with_fallback_core(
    model_name: &str,
    quiet: bool,
    log: &mut dyn FnMut(&str),
) -> Result<LoadedModel, String> {
    let model_name = validate_model_name(model_name)?;
    let force_cpu = gpu::force_cpu_from_env();
    let chain = fallback_chain_from(model_name);

    let available: Vec<(&str, String)> = chain
        .iter()
        .filter_map(|&candidate| {
            let path = default_model_path(candidate);
            if !path.is_file() {
                return None;
            }
            path.to_str().map(|s| (candidate, s.to_string()))
        })
        .collect();

    if available.is_empty() {
        return Err(format!(
            "no whisper model file found for '{}' (expected {}) or any fallback",
            model_name,
            default_model_path(model_name).display()
        ));
    }

    if force_cpu {
        let (candidate, ref path_str) = available[0];
        if candidate == model_name {
            log(&format!(
                "[whisper] WHISPER_NO_GPU set — loading {candidate} on CPU"
            ));
        } else {
            log(&format!(
                "[whisper] WHISPER_NO_GPU set — using {candidate} on CPU (fell back from {model_name})"
            ));
        }
        return try_load_cpu_inner(path_str, candidate.to_string(), quiet, log);
    }

    let candidates = gpu::gpu_candidates_from_env();
    let probed = gpu::probe_gpu_vram(&candidates);

    for &(candidate, ref path_str) in &available {
        let needed = vram_for_model(candidate);
        if let Some((ctx, dev)) =
            try_load_on_gpus(path_str, candidate, needed, &probed, quiet, log)
        {
            if candidate != model_name {
                log(&format!(
                    "[whisper] loaded {candidate} on GPU {dev} (fell back from {model_name})"
                ));
            } else {
                log(&format!("[whisper] loaded {candidate} on GPU {dev}"));
            }
            return Ok(LoadedModel {
                ctx,
                model_label: candidate.to_string(),
                backend: format!("GPU {dev}"),
            });
        }
    }

    let (candidate, ref path_str) = available[0];
    log(&format!(
        "[whisper] all GPU options exhausted — loading {candidate} on CPU"
    ));
    if candidate != model_name {
        log(&format!("[whisper] (fell back from {model_name})"));
    }
    try_load_cpu_inner(path_str, candidate.to_string(), quiet, log)
}

/// Loads an explicit model path with metadata (`backend`, `model_label`), quiet for TUIs.
pub fn try_load_model_quiet<F: FnMut(&str)>(
    model_path: &str,
    mut on_status: F,
) -> Result<LoadedModel, String> {
    load_model_core(model_path, true, &mut on_status)
}

/// Loads a model name with VRAM fallback and metadata (`backend`, `model_label`), quiet for TUIs.
pub fn try_load_model_with_fallback_quiet<F: FnMut(&str)>(
    model_name: &str,
    mut on_status: F,
) -> Result<LoadedModel, String> {
    load_model_with_fallback_core(model_name, true, &mut on_status)
}

/// Fallible version of [`load_ctx`].
pub fn try_load_ctx(model_path: &str) -> Result<WhisperContext, String> {
    load_model_core(model_path, false, &mut |msg| eprintln!("{msg}")).map(|m| m.ctx)
}

/// Quiet variant of [`try_load_ctx`] for TUI callers.
pub fn try_load_ctx_quiet<F: FnMut(&str)>(
    model_path: &str,
    on_status: F,
) -> Result<WhisperContext, String> {
    try_load_model_quiet(model_path, on_status).map(|m| m.ctx)
}

/// Load a WhisperContext from a GGML `.bin` file, panicking on failure.
pub fn load_ctx(model_path: &str) -> WhisperContext {
    try_load_ctx(model_path).unwrap_or_else(|e| panic!("{e}"))
}

/// Fallible version of [`load_ctx_with_fallback`].
pub fn try_load_ctx_with_fallback(model_name: &str) -> Result<WhisperContext, String> {
    load_model_with_fallback_core(model_name, false, &mut |msg| eprintln!("{msg}")).map(|m| m.ctx)
}

/// Quiet variant of [`try_load_ctx_with_fallback`] for TUI callers.
pub fn try_load_ctx_with_fallback_quiet<F: FnMut(&str)>(
    model_name: &str,
    on_status: F,
) -> Result<WhisperContext, String> {
    try_load_model_with_fallback_quiet(model_name, on_status).map(|m| m.ctx)
}

/// Load a WhisperContext, automatically falling back to smaller models when VRAM is tight.
pub fn load_ctx_with_fallback(model_name: &str) -> WhisperContext {
    try_load_ctx_with_fallback(model_name).unwrap_or_else(|e| panic!("{e}"))
}

fn effective_language(language: Option<&str>) -> Option<&str> {
    match language {
        None | Some("") | Some("auto") => None,
        Some(code) => Some(code),
    }
}

/// Transcribes mono `i16` samples at `input_rate` Hz using a reusable
/// [`WhisperState`] and optional language (`None` or `"auto"` = auto-detect).
pub fn transcribe_with_state(
    state: &mut WhisperState,
    samples: &[i16],
    input_rate: u32,
    language: Option<&str>,
    quiet: bool,
) -> Result<Option<String>, String> {
    let lang = effective_language(language);
    let mut run = || -> Result<Option<String>, String> {
        let samples_16k = resample_to_16k(samples, input_rate);
        if !passes_vad(&samples_16k, VAD_RMS_THRESHOLD) {
            return Ok(None);
        }

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(lang);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_no_context(true);

        state
            .full(params, &samples_16k)
            .map_err(|e| format!("whisper inference failed: {e}"))?;

        let n_segs = state
            .full_n_segments()
            .map_err(|e| format!("failed to query whisper segments: {e}"))?;
        let mut parts: Vec<String> = Vec::new();
        for i in 0..n_segs {
            if let Ok(text) = state.full_get_segment_text(i) {
                let t = text.trim();
                if !t.is_empty() {
                    parts.push(t.to_string());
                }
            }
        }

        let text = parts.join(" ");
        Ok(if text.is_empty() { None } else { Some(text) })
    };

    if quiet { quiet_stderr(run) } else { run() }
}

/// Transcribes mono `i16` samples recorded at `input_rate` Hz, returning
/// `Err` on inference/state-creation failures rather than masking them as silence.
pub fn transcribe_i16_rate(
    ctx: &WhisperContext,
    samples: &[i16],
    input_rate: u32,
    language: Option<&str>,
    quiet: bool,
) -> Result<Option<String>, String> {
    let mut state = if quiet {
        quiet_stderr(|| ctx.create_state())
    } else {
        ctx.create_state()
    }
    .map_err(|e| format!("failed to allocate whisper state: {e}"))?;

    transcribe_with_state(&mut state, samples, input_rate, language, quiet)
}

/// Backwards-compatible convenience wrapper for 32 kHz mono `i16` English samples.
pub fn transcribe_i16(ctx: &WhisperContext, samples_32k: &[i16]) -> Option<String> {
    transcribe_i16_rate(ctx, samples_32k, SAMPLE_RATE, Some("en"), false)
        .ok()
        .flatten()
}
