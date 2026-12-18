use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

/// Whisper expects 16 kHz mono f32 audio.
pub const WHISPER_SAMPLE_RATE: u32 = 16_000;

/// Valid input sample-rate range (Hz). Rejecting extreme rates prevents huge
/// upsampling ratios from causing OOM allocations.
pub const MIN_INPUT_SAMPLE_RATE: u32 = 4_000;
pub const MAX_INPUT_SAMPLE_RATE: u32 = 384_000;

/// Maximum output samples per single resample call (~5 minutes at 16 kHz).
const MAX_RESAMPLED_SAMPLES: usize = 16_000 * 300;

/// Fixed resampler chunk size (1024 input samples ≈ 32 ms at 32 kHz).
/// Always larger than `sinc_len` (256) so `SincFixedIn` initializes reliably
/// even for tiny input buffers (via `process_partial`).
const RESAMPLE_CHUNK_SIZE: usize = 1024;

/// Resample arbitrary-rate mono `i16` → 16 kHz mono `f32`.
///
/// - When `input_rate == 16_000`, converts directly to `[-1.0, 1.0]` without
///   resampling overhead.
/// - For other rates in `4_000..=384_000` Hz, streams through `SincFixedIn` in
///   bounded chunks and flushes the full filter delay so short utterances are
///   never truncated or replaced by leading filter zeros.
/// - Returns an empty `Vec` for empty input or out-of-range sample rates.
pub fn resample_to_16k(samples_i16: &[i16], input_rate: u32) -> Vec<f32> {
    if samples_i16.is_empty()
        || !(MIN_INPUT_SAMPLE_RATE..=MAX_INPUT_SAMPLE_RATE).contains(&input_rate)
    {
        return Vec::new();
    }

    let samples_f32: Vec<f32> = samples_i16
        .iter()
        .map(|&s| f32::from(s) / 32_768.0)
        .collect();

    if input_rate == WHISPER_SAMPLE_RATE {
        return samples_f32;
    }

    let ratio = f64::from(WHISPER_SAMPLE_RATE) / f64::from(input_rate);
    let expected_out = ((samples_f32.len() as f64) * ratio).ceil() as usize;
    if expected_out == 0 || expected_out > MAX_RESAMPLED_SAMPLES {
        return Vec::new();
    }

    let params = SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };

    let chunk_size = RESAMPLE_CHUNK_SIZE;
    let mut resampler = match SincFixedIn::<f32>::new(ratio, 2.0, params, chunk_size, 1) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[whisper] resampler init error: {e}");
            return Vec::new();
        }
    };

    let mut out = Vec::with_capacity(expected_out.saturating_add(chunk_size));

    let mut pos = 0;
    while pos + chunk_size <= samples_f32.len() {
        match resampler.process(&[&samples_f32[pos..pos + chunk_size]], None) {
            Ok(mut block) => {
                if let Some(ch) = block.pop() {
                    out.extend_from_slice(&ch);
                }
            }
            Err(e) => {
                eprintln!("[whisper] resample error: {e}");
                return Vec::new();
            }
        }
        pos += chunk_size;
    }

    if pos < samples_f32.len() {
        // Pad the final partial chunk with zeros and run a full `process()` call
        // rather than `process_partial()`, which would truncate and discard
        // delayed output samples from the real audio inside the filter window.
        let mut padded = vec![0.0f32; chunk_size];
        let rem = &samples_f32[pos..];
        padded[..rem.len()].copy_from_slice(rem);
        match resampler.process(&[&padded[..]], None) {
            Ok(mut block) => {
                if let Some(ch) = block.pop() {
                    out.extend_from_slice(&ch);
                }
            }
            Err(e) => {
                eprintln!("[whisper] resample tail error: {e}");
                return Vec::new();
            }
        }
    }

    // `SincFixedIn` initializes `last_index = -(sinc_len / 2)`, so `out[0]` is
    // already aligned with `samples_f32[0]` (no leading zeros to drain). However,
    // each `process()` stops `sinc_len / 2` input samples before the end of its
    // chunk, holding that tail in its internal history buffer until another chunk
    // arrives. Feed zero-padded chunks until `out` reaches `expected_out` so the
    // end of the utterance is flushed cleanly.
    let zeros = vec![0.0f32; chunk_size];
    for _ in 0..32 {
        if out.len() >= expected_out {
            break;
        }
        match resampler.process(&[&zeros[..]], None) {
            Ok(mut block) => {
                if let Some(ch) = block.pop() {
                    out.extend_from_slice(&ch);
                }
            }
            Err(_) => break,
        }
    }

    if out.len() > expected_out {
        out.truncate(expected_out);
    }

    out
}

/// Resample 32 kHz mono `i16` → 16 kHz mono `f32` using sinc interpolation.
pub fn resample_32k_to_16k(samples_i16: &[i16]) -> Vec<f32> {
    resample_to_16k(samples_i16, crate::audio::SAMPLE_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{passes_vad, rms_f32, VAD_RMS_THRESHOLD};

    #[test]
    fn resample_handles_empty_invalid_rates_tiny_short_extreme_and_valid_buffers() {
        assert!(resample_32k_to_16k(&[]).is_empty());
        assert!(resample_to_16k(&[1000i16; 64], 0).is_empty());
        assert!(resample_to_16k(&[1000i16; 64], 1).is_empty());
        assert!(resample_to_16k(&[1000i16; 64], 999_999).is_empty());

        // Direct 16 kHz pass-through normalizes without resampling
        let direct = resample_to_16k(&[16_384, -16_384, 0], 16_000);
        assert_eq!(direct.len(), 3);
        assert!((direct[0] - 0.5).abs() < 1e-6);
        assert!((direct[1] + 0.5).abs() < 1e-6);
        assert_eq!(direct[2], 0.0);

        // Short 64-sample buffer (< sinc_len/2 = 128) MUST preserve signal at start!
        let short_sig = vec![16_000i16; 64];
        let short_out = resample_32k_to_16k(&short_sig);
        assert_eq!(short_out.len(), 32);
        assert!(
            rms_f32(&short_out).unwrap_or(0.0) > 0.4,
            "short buffer signal lost: {short_out:?}"
        );

        // Signal exclusively in the final 200 samples (tail) MUST NOT be truncated!
        let mut tail_only = vec![0i16; 3200];
        for s in &mut tail_only[3000..3200] {
            *s = 16_000;
        }
        let tail_out = resample_32k_to_16k(&tail_only);
        assert_eq!(tail_out.len(), 1600);
        assert!(
            rms_f32(&tail_out[1500..1600]).unwrap_or(0.0) > 0.4,
            "tail signal was truncated"
        );

        // Tiny and boundary buffers must never panic
        for len in [1usize, 2, 3, 10, 64, 128, 255, 256, 4095, 4096, 4097] {
            let out = resample_32k_to_16k(&vec![1000i16; len]);
            assert!(out.iter().all(|s| s.is_finite()));
        }

        let min_out = resample_32k_to_16k(&[i16::MIN; 3200]);
        assert!(!min_out.is_empty());
        assert!(min_out.iter().all(|s| s.is_finite()));

        let max_out = resample_32k_to_16k(&[i16::MAX; 3200]);
        assert!(!max_out.is_empty());
        assert!(max_out.iter().all(|s| s.is_finite()));

        // 0.1 s at 32 kHz (3200 samples) -> 1600 samples with signal preserved
        let sine_32k: Vec<i16> = (0..3200)
            .map(|i| {
                ((2.0 * std::f32::consts::PI * 440.0 * i as f32 / 32_000.0).sin() * 16_000.0)
                    as i16
            })
            .collect();
        let out = resample_32k_to_16k(&sine_32k);
        assert!(out.len() >= 1500 && out.len() <= 1600, "got {}", out.len());
        assert!(out.iter().all(|s| s.is_finite()));
        assert!(passes_vad(&out, VAD_RMS_THRESHOLD));

        // Multi-chunk 48 kHz -> 16 kHz (0.5 s = 24000 samples -> 8000 samples)
        let sine_48k: Vec<i16> = (0..24_000)
            .map(|i| {
                ((2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 16_000.0)
                    as i16
            })
            .collect();
        let out_48 = resample_to_16k(&sine_48k, 48_000);
        assert!(
            out_48.len() >= 7800 && out_48.len() <= 8000,
            "got {}",
            out_48.len()
        );
        assert!(out_48.iter().all(|s| s.is_finite()));
        assert!(passes_vad(&out_48, VAD_RMS_THRESHOLD));
    }
}
