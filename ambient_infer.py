#!/usr/bin/env python3
"""
ambient_infer.py — legacy inference-only daemon for voice-input ambient mode (Tier 2).

Reads WAV file paths from stdin (one per line).
For each path: transcribes the WAV, emits JSON utterance to stdout.

JSON protocol (stdout):
  {"type":"status",    "msg":"..."}
  {"type":"utterance", "text":"...", "timed":"...", "words":[...], "ts":"ISO8601"}
  {"type":"done"}

Security note: input files are NEVER deleted unless `--unlink-temp` is explicitly
passed AND the file is a UID-owned regular non-symlink `.wav` inside the system
temp directory (unlinked via `O_DIRECTORY | O_NOFOLLOW` + `dir_fd`).
"""

from __future__ import annotations

import argparse
from datetime import datetime, timezone
from pathlib import Path
import signal
import sys
from typing import Any

from voice_py_common import (
    ShutdownSignal,
    emit,
    emit_best_effort,
    ensure_cuda_ld_path,
    extract_words,
    load_whisper_model,
    safe_unlink_temp_wav,
)


def load_model() -> Any:
    return load_whisper_model(on_status=lambda msg: emit({"type": "status", "msg": msg}))


def transcribe_wav(wav_path: str, model: Any, *, unlink_temp: bool = False) -> None:
    if not wav_path or "\x00" in wav_path:
        emit_best_effort({"type": "status", "msg": "infer error: invalid wav path"})
        return
    p = Path(wav_path)
    if not p.is_file():
        emit_best_effort({"type": "status", "msg": f"infer error: file not found: {wav_path}"})
        return

    succeeded = False
    try:
        segs, _ = model.transcribe(
            wav_path,
            beam_size=5,
            language="en",
            word_timestamps=True,
            vad_filter=True,
        )
        plain, timed, words = extract_words(segs)
        if plain:
            emit(
                {
                    "type": "utterance",
                    "text": " ".join(plain),
                    "timed": " ".join(timed),
                    "words": words,
                    "ts": datetime.now(timezone.utc).isoformat(),
                }
            )
        succeeded = True
    except BrokenPipeError:
        raise
    except Exception as exc:
        emit_best_effort({"type": "status", "msg": f"infer error: {exc}"})
    finally:
        # Only unlink validated UID-owned temp .wav files on successful processing.
        if unlink_temp and succeeded:
            safe_unlink_temp_wav(wav_path)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Legacy ambient WAV inference daemon")
    parser.add_argument(
        "--unlink-temp",
        action="store_true",
        help="Delete processed UID-owned .wav files located inside the system temp directory",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> None:
    args = parse_args(argv)
    ensure_cuda_ld_path()
    model = load_model()
    emit({"type": "status", "msg": "Recording"})

    # Raise ShutdownSignal so PEP 475 blocking stdin iteration interrupts cleanly
    # without calling non-reentrant locks or stdio inside the signal handler.
    def _handle_signal(*_: Any) -> None:
        raise ShutdownSignal()

    signal.signal(signal.SIGINT, _handle_signal)
    signal.signal(signal.SIGTERM, _handle_signal)

    try:
        for line in sys.stdin:
            wav_path = line.strip()
            if wav_path:
                transcribe_wav(wav_path, model, unlink_temp=args.unlink_temp)
    except (KeyboardInterrupt, ShutdownSignal, BrokenPipeError):
        pass
    finally:
        emit_best_effort({"type": "done"})


if __name__ == "__main__":
    main()
