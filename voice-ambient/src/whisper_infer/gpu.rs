use std::process::Command;
use std::time::Duration;

use crate::process;

const NVIDIA_SMI_TIMEOUT: Duration = Duration::from_secs(3);

/// Resolved GPU candidate pairing a logical CUDA device index (passed to
/// `whisper_rs`) with its corresponding `nvidia-smi --id` identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuCandidate {
    pub cuda_index: i32,
    pub smi_id: String,
}

pub fn parse_bool_env(val: &str) -> bool {
    let v = val.trim();
    v == "1" || v.eq_ignore_ascii_case("true")
}

/// Parses `CUDA_VISIBLE_DEVICES` into an ordered list of physical GPU IDs / UUIDs.
/// Returns `Some(vec![])` if explicitly set to empty or `-1` (hides all GPUs),
/// or `None` if unset.
pub fn parse_cuda_visible_devices(raw: Option<&str>) -> Option<Vec<String>> {
    let val = raw?.trim();
    if val.is_empty() || val == "-1" {
        return Some(Vec::new());
    }
    let list: Vec<String> = val
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "-1")
        .map(str::to_string)
        .collect();
    Some(list)
}

pub fn resolve_gpu_devices(override_val: Option<&str>) -> Vec<i32> {
    match override_val
        .and_then(|s| s.trim().parse::<i32>().ok())
        .filter(|&d| d >= 0)
    {
        Some(d) => vec![d],
        None => vec![1, 0], // RTX 3080 first, then RTX 5080 on dual-GPU workstations
    }
}

/// Maps logical CUDA indices against `CUDA_VISIBLE_DEVICES` (if set) and
/// detected GPU count (when known), preventing out-of-range queries on
/// single-GPU systems and respecting `CUDA_VISIBLE_DEVICES` remapping.
pub fn resolve_gpu_candidates(
    override_val: Option<&str>,
    cuda_visible: Option<&str>,
    detected_gpu_count: Option<usize>,
) -> Vec<GpuCandidate> {
    if let Some(visible) = parse_cuda_visible_devices(cuda_visible) {
        if visible.is_empty() {
            return Vec::new();
        }
        let requested = match override_val
            .and_then(|s| s.trim().parse::<i32>().ok())
            .filter(|&d| d >= 0)
        {
            Some(d) => vec![d],
            None => (0..visible.len() as i32).rev().collect(),
        };
        return requested
            .into_iter()
            .filter_map(|idx| {
                visible.get(idx as usize).map(|smi_id| GpuCandidate {
                    cuda_index: idx,
                    smi_id: smi_id.clone(),
                })
            })
            .collect();
    }

    let mut devices = resolve_gpu_devices(override_val);
    if override_val.is_none() {
        if let Some(count) = detected_gpu_count {
            devices.retain(|&d| (d as usize) < count);
            if devices.is_empty() && count > 0 {
                devices = (0..count as i32).rev().collect();
            }
        }
    }

    devices
        .into_iter()
        .map(|idx| GpuCandidate {
            cuda_index: idx,
            smi_id: idx.to_string(),
        })
        .collect()
}

pub fn force_cpu_from_env() -> bool {
    std::env::var("WHISPER_NO_GPU")
        .map(|v| parse_bool_env(&v))
        .unwrap_or(false)
}

pub fn gpu_candidates_from_env() -> Vec<GpuCandidate> {
    let override_val = std::env::var("WHISPER_GPU_DEVICE").ok();
    let cuda_visible = std::env::var("CUDA_VISIBLE_DEVICES").ok();
    let count = if override_val.is_none() && cuda_visible.is_none() {
        query_gpu_names().map(|n| n.len())
    } else {
        None
    };
    resolve_gpu_candidates(override_val.as_deref(), cuda_visible.as_deref(), count)
}

/// Query free VRAM (MiB) for a specific `nvidia-smi --id` (index or UUID) with
/// a hard timeout so a wedged NVIDIA driver cannot hang startup/inference.
pub fn free_vram_mb_by_id(smi_id: &str) -> Option<u64> {
    if smi_id.is_empty()
        || !smi_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'.'))
    {
        return None;
    }
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=memory.free",
        "--format=csv,noheader,nounits",
        &format!("--id={smi_id}"),
    ]);
    let out = process::run_command_with_timeout(&mut cmd, NVIDIA_SMI_TIMEOUT)?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()?.trim().parse().ok()
}

/// Probes free VRAM once per candidate GPU so fallback chains never invoke
/// `nvidia-smi` `O(models × devices)` times.
pub fn probe_gpu_vram(candidates: &[GpuCandidate]) -> Vec<(i32, Option<u64>)> {
    candidates
        .iter()
        .map(|c| (c.cuda_index, free_vram_mb_by_id(&c.smi_id)))
        .collect()
}

/// Queries GPU model names via `nvidia-smi` with a hard timeout.
/// Returns `None` if `nvidia-smi` is unavailable, times out, or fails.
pub fn query_gpu_names() -> Option<Vec<String>> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=name", "--format=csv,noheader"]);
    let out = process::run_command_with_timeout(&mut cmd, NVIDIA_SMI_TIMEOUT)?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let names: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    if names.is_empty() { None } else { Some(names) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_env_helpers() {
        assert!(parse_bool_env("1"));
        assert!(parse_bool_env("true"));
        assert!(parse_bool_env("TRUE"));
        assert!(parse_bool_env(" 1 "));
        assert!(!parse_bool_env("0"));
        assert!(!parse_bool_env("false"));
        assert!(!parse_bool_env(""));

        assert_eq!(resolve_gpu_devices(None), vec![1, 0]);
        assert_eq!(resolve_gpu_devices(Some("0")), vec![0]);
        assert_eq!(resolve_gpu_devices(Some(" 2 ")), vec![2]);
        assert_eq!(resolve_gpu_devices(Some("-1")), vec![1, 0]);
        assert_eq!(resolve_gpu_devices(Some("-999")), vec![1, 0]);
        assert_eq!(resolve_gpu_devices(Some("invalid")), vec![1, 0]);
    }

    #[test]
    fn resolve_gpu_candidates_respects_cuda_visible_devices_and_single_gpu() {
        // Single-GPU machine skips nonexistent device 1
        assert_eq!(
            resolve_gpu_candidates(None, None, Some(1)),
            vec![GpuCandidate {
                cuda_index: 0,
                smi_id: "0".to_string()
            }]
        );

        // CUDA_VISIBLE_DEVICES="" or "-1" hides all GPUs
        assert!(resolve_gpu_candidates(None, Some(""), None).is_empty());
        assert!(resolve_gpu_candidates(None, Some("-1"), None).is_empty());

        // CUDA_VISIBLE_DEVICES="1" maps logical CUDA 0 -> physical nvidia-smi id 1
        assert_eq!(
            resolve_gpu_candidates(None, Some("1"), None),
            vec![GpuCandidate {
                cuda_index: 0,
                smi_id: "1".to_string()
            }]
        );

        // CUDA_VISIBLE_DEVICES="GPU-abc,GPU-def" + WHISPER_GPU_DEVICE=1 -> logical 1, UUID GPU-def
        assert_eq!(
            resolve_gpu_candidates(Some("1"), Some("GPU-abc,GPU-def"), None),
            vec![GpuCandidate {
                cuda_index: 1,
                smi_id: "GPU-def".to_string()
            }]
        );
    }
}
