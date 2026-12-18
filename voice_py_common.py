"""Shared helpers for the legacy Python voice-input scripts."""

from __future__ import annotations

import ctypes
import json
import math
import os
from pathlib import Path
import re
import stat
import tempfile
import threading
from typing import Any, Callable, Iterable

_SUP_MAP = str.maketrans("0123456789.", "⁰¹²³⁴⁵⁶⁷⁸⁹·")
_EMIT_LOCK = threading.Lock()
_MODEL_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")
_BIDI_CONTROLS = frozenset(
    {
        "\u061c",
        "\u200e",
        "\u200f",
        "\u202a",
        "\u202b",
        "\u202c",
        "\u202d",
        "\u202e",
        "\u2066",
        "\u2067",
        "\u2068",
        "\u2069",
    }
)
_ANSI_RE = re.compile(
    r"\x1b\[[0-?]*[ -/]*[@-~]"
    r"|\x9b[0-?]*[ -/]*[@-~]"
    r"|\x1b[\]PX^_][^\x07\x1b\x9c]*(?:\x07|\x1b\\|\x9c|$)"
    r"|[\x90\x98\x9d\x9e\x9f][^\x07\x1b\x9c]*(?:\x07|\x1b\\|\x9c|$)"
    r"|\x1b[@-Z\\-_]"
)


class ShutdownSignal(BaseException):
    """Raised from POSIX signal handlers to cleanly unwind blocking PEP 475 I/O."""


def ensure_cuda_ld_path() -> None:
    """Prepend Ollama's bundled CUDA lib dir and preload libcublas if present.

    On Linux, mutating `LD_LIBRARY_PATH` after process start does not affect
    `dlopen()` inside the current process, so we also preload `libcublas.so.12`
    with `RTLD_GLOBAL` when available.
    """
    ollama_lib = "/usr/lib/ollama"
    current = os.environ.get("LD_LIBRARY_PATH", "")
    parts = [p for p in current.split(":") if p]
    if ollama_lib not in parts:
        os.environ["LD_LIBRARY_PATH"] = ":".join([ollama_lib, *parts])

    cublas = Path(ollama_lib) / "libcublas.so.12"
    if cublas.is_file():
        try:
            ctypes.CDLL(str(cublas), mode=ctypes.RTLD_GLOBAL)
        except OSError:
            pass


def emit(obj: dict[str, Any]) -> None:
    """Thread-safely emit a single JSON line to stdout."""
    line = json.dumps(obj, ensure_ascii=False)
    with _EMIT_LOCK:
        print(line, flush=True)


def emit_best_effort(obj: dict[str, Any]) -> None:
    """Emit JSON line while ignoring closed stdout (`BrokenPipeError`)."""
    try:
        emit(obj)
    except BrokenPipeError:
        pass


def validate_model_name(name: str) -> str:
    """Validate Whisper model identifier against a strict allowlist."""
    if not name or ".." in name or not _MODEL_NAME_RE.match(name):
        raise ValueError(f"invalid whisper model name: {name!r}")
    return name


def clamp_prob(prob: float) -> float:
    """Clamp word probability into [0.0, 1.0], treating NaN/non-finite as 0.0."""
    if not isinstance(prob, (int, float)) or not math.isfinite(prob):
        return 0.0
    return max(0.0, min(1.0, float(prob)))


def sup_time(seconds: float) -> tuple[str, str]:
    """Return `(raw_str, ansi_str)` for a superscript timestamp, e.g. `('¹²·³ˢ', '...')`."""
    safe = float(seconds) if isinstance(seconds, (int, float)) and math.isfinite(seconds) else 0.0
    if safe < 0.0:
        safe = 0.0
    raw = f"{safe:.1f}ˢ".translate(_SUP_MAP)
    return raw, f"\033[2m{raw}\033[0m"


def sanitize_terminal_text(text: str) -> str:
    """Strip 7/8-bit ANSI escape sequences, Bidi overrides, and C0/C1 control chars."""
    stripped = _ANSI_RE.sub("", text)
    out_chars: list[str] = []
    for ch in stripped:
        code = ord(ch)
        if ch in ("\n", "\r", "\t"):
            out_chars.append(" ")
        elif code < 0x20 or (0x7F <= code <= 0x9F) or ch in _BIDI_CONTROLS:
            continue
        else:
            out_chars.append(ch)
    return "".join(out_chars)


def extract_words(
    segments: Iterable[Any],
) -> tuple[list[str], list[str], list[dict[str, Any]]]:
    """Extract `(plain_words, timed_words, word_dicts)` from faster-whisper segments."""
    plain: list[str] = []
    timed: list[str] = []
    words: list[dict[str, Any]] = []
    for seg in segments:
        for w in getattr(seg, "words", None) or []:
            token = sanitize_terminal_text(getattr(w, "word", "")).strip()
            if not token:
                continue
            start = getattr(w, "start", 0.0)
            end = getattr(w, "end", 0.0)
            prob = clamp_prob(getattr(w, "probability", 0.0))
            ts_raw, _ = sup_time(start)
            plain.append(token)
            timed.append(f"{token}{ts_raw}")
            words.append(
                {
                    "word": token,
                    "start": start,
                    "end": end,
                    "prob": prob,
                }
            )
    return plain, timed, words


def is_safe_temp_wav(path_str: str) -> bool:
    """Return True iff `path_str` is a UID-owned regular non-symlink `.wav` inside temp dir."""
    if not path_str or "\x00" in path_str:
        return False
    p = Path(path_str)
    if p.suffix.lower() != ".wav":
        return False
    try:
        st = os.lstat(p)
        if not stat.S_ISREG(st.st_mode) or st.st_uid != os.getuid():
            return False
        resolved = p.resolve(strict=True)
        tmp_root = Path(tempfile.gettempdir()).resolve(strict=True)
        return resolved.is_relative_to(tmp_root)
    except OSError:
        return False


def safe_unlink_temp_wav(path_str: str) -> bool:
    """Atomically verify and unlink a UID-owned regular `.wav` inside temp dir via `dir_fd`."""
    if not is_safe_temp_wav(path_str):
        return False
    p = Path(path_str)
    parent = p.parent
    name = p.name
    if not name or name in (".", ".."):
        return False

    dir_flags = os.O_RDONLY | getattr(os, "O_DIRECTORY", 0) | getattr(os, "O_NOFOLLOW", 0)
    try:
        dir_fd = os.open(parent, dir_flags)
    except OSError:
        return False
    try:
        st = os.lstat(name, dir_fd=dir_fd)
        if not stat.S_ISREG(st.st_mode) or st.st_uid != os.getuid():
            return False
        os.unlink(name, dir_fd=dir_fd)
        return True
    except OSError:
        return False
    finally:
        os.close(dir_fd)


def load_whisper_model(
    model_size: str | None = None,
    on_status: Callable[[str], None] | None = None,
) -> Any:
    """Load a validated faster-whisper model on CUDA float16, falling back to CPU int8."""
    ensure_cuda_ld_path()
    size = validate_model_name(model_size or os.getenv("VOICE_WHISPER_MODEL", "large-v3"))
    from faster_whisper import WhisperModel

    try:
        model = WhisperModel(size, device="cuda", compute_type="float16")
        if on_status:
            on_status(f"GPU (cuda/float16) model={size}")
        return model
    except Exception as exc:
        if on_status:
            on_status(f"CPU fallback ({type(exc).__name__}) model={size}")
        return WhisperModel(size, device="cpu", compute_type="int8")
