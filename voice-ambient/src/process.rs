use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Maximum bytes read from a timed subprocess's stdout to prevent unbounded memory growth.
const MAX_STDOUT_BYTES: u64 = 64 * 1024;

/// Maximum time spent trying to reap a killed child (guards against `D`-state wedged
/// processes such as a hung NVIDIA driver blocking `nvidia-smi` indefinitely).
const REAP_TIMEOUT: Duration = Duration::from_millis(200);

/// Captured result from [`run_command_with_timeout`].
#[derive(Debug)]
pub struct CommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

/// Terminates the child's entire process group (`-pid`) and reaps with a bounded
/// wait so an uninterruptible `D`-state process cannot hang the caller forever.
pub fn kill_and_reap_bounded(child: &mut Child) {
    let pid = child.id() as libc::pid_t;
    if pid > 0 {
        // SAFETY: child was placed in its own process group via `setpgid(0, 0)`.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    let _ = child.kill();

    let reap_deadline = Instant::now() + REAP_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => {
                if Instant::now() >= reap_deadline {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Runs `cmd` in its own process group with stdin/stderr detached and stdout
/// piped, enforcing `timeout`.
///
/// Returns `None` if spawning fails or if the process does not exit before
/// `timeout` (in which case its entire process group is killed and reaped with
/// a bounded timeout).
pub fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<CommandOutput> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    // Place the child in its own process group so timeout kills grandchildren too.
    // SAFETY: `setpgid(0, 0)` is async-signal-safe under POSIX.
    unsafe {
        cmd.pre_exec(|| {
            let _ = libc::setpgid(0, 0);
            Ok(())
        });
    }

    let mut child = cmd.spawn().ok()?;
    let stdout_pipe = child.stdout.take();

    let (stdout_tx, stdout_rx) = mpsc::sync_channel::<Vec<u8>>(1);
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            let _ = pipe.take(MAX_STDOUT_BYTES).read_to_end(&mut buf);
        }
        let _ = stdout_tx.send(buf);
    });

    // Avoid panicking on `Instant::now() + Duration::MAX`.
    let deadline = Instant::now().checked_add(timeout);

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = match deadline {
                    Some(dl) => {
                        let rem = dl.saturating_duration_since(Instant::now());
                        stdout_rx.recv_timeout(rem).unwrap_or_default()
                    }
                    None => stdout_rx.recv().unwrap_or_default(),
                };
                return Some(CommandOutput { status, stdout });
            }
            Ok(None) => {
                if let Some(dl) = deadline {
                    let now = Instant::now();
                    if now >= dl {
                        kill_and_reap_bounded(&mut child);
                        return None;
                    }
                    let remaining = dl.saturating_duration_since(now);
                    thread::sleep(remaining.min(Duration::from_millis(15)));
                } else {
                    thread::sleep(Duration::from_millis(15));
                }
            }
            Err(_) => {
                kill_and_reap_bounded(&mut child);
                return None;
            }
        }
    }
}

/// Checks if `path` points to a regular file executable by the current user
/// (following symlinks).
pub fn is_executable_file(path: &Path) -> bool {
    let is_file = std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false);
    if !is_file {
        return false;
    }
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c_path` is a valid NUL-terminated string; `access(X_OK)` is read-only.
    unsafe { libc::access(c_path.as_ptr(), libc::X_OK) == 0 }
}

/// Resolves an executable exclusively by searching `PATH` (never checking the
/// current executable's directory first — use this for system utilities like
/// `xclip`/`xsel`/`wl-copy` to avoid local shadowing).
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('\0') || name.contains('/') {
        return None;
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Resolves a companion executable by checking the current binary's sibling
/// directory first, then falling back to searching `PATH`.
pub fn find_binary_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('\0') || name.contains('/') {
        return None;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    find_in_path(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn fast_command_succeeds_and_captures_stdout() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf 'hello\\n'"]);
        let out = run_command_with_timeout(&mut cmd, Duration::from_secs(2))
            .expect("fast command should succeed");
        assert!(out.status.success());
        assert_eq!(out.stdout, b"hello\n");
    }

    #[test]
    fn hanging_command_is_killed_at_timeout() {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30"]);
        let out = run_command_with_timeout(&mut cmd, Duration::from_millis(120));
        let elapsed = start.elapsed();
        assert!(out.is_none(), "hanging command must return None on timeout");
        assert!(
            elapsed < Duration::from_secs(2),
            "timeout took too long: {elapsed:?}"
        );
    }

    #[test]
    fn missing_binary_returns_none() {
        let mut cmd = Command::new("/nonexistent/definitely-not-a-binary-xyz");
        assert!(run_command_with_timeout(&mut cmd, Duration::from_millis(100)).is_none());
    }

    #[test]
    fn extreme_timeout_does_not_panic() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf 'ok'"]);
        let out = run_command_with_timeout(&mut cmd, Duration::MAX)
            .expect("Duration::MAX must not panic");
        assert_eq!(out.stdout, b"ok");
    }

    #[test]
    fn grandchild_holding_stdout_does_not_hang_past_timeout() {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "(sleep 10) & exit 0"]);
        let out = run_command_with_timeout(&mut cmd, Duration::from_millis(150));
        let elapsed = start.elapsed();
        assert!(out.is_some());
        assert!(
            elapsed < Duration::from_secs(2),
            "stdout drain hung on grandchild: {elapsed:?}"
        );
    }

    #[test]
    fn large_stdout_is_capped_without_deadlock() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "dd if=/dev/zero bs=1024 count=256 2>/dev/null"]);
        let out = run_command_with_timeout(&mut cmd, Duration::from_secs(2));
        if let Some(res) = out {
            assert!(res.stdout.len() as u64 <= MAX_STDOUT_BYTES);
        }
    }

    #[test]
    fn find_binary_and_in_path_reject_empty_nul_and_slashes() {
        for bad in ["", "voice\0input", "../sh", "/bin/sh"] {
            assert!(find_binary_path(bad).is_none());
            assert!(find_in_path(bad).is_none());
        }
        assert!(find_in_path("sh").is_some());
    }

    #[test]
    fn is_executable_file_distinguishes_dirs_nonexec_and_exec() {
        let dir = std::env::temp_dir().join(format!(
            "voice-ambient-proc-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        assert!(!is_executable_file(&dir));

        let nonexec = dir.join("nonexec");
        std::fs::write(&nonexec, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&nonexec, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!is_executable_file(&nonexec));

        let exec = dir.join("exec");
        std::fs::write(&exec, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(is_executable_file(&exec));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
