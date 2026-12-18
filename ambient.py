#!/usr/bin/env python3
"""
ambient.py — legacy continuous microphone transcription for voice-input --ambient mode.

Emits JSON lines to stdout:
  {"type":"status",    "msg":"..."}
  {"type":"level",     "rms":0.0-1.0}
  {"type":"utterance", "text":"...", "timed":"...", "words":[...], "ts":"ISO8601"}
  {"type":"done"}

Audio is captured in 100 ms slices (for VU level) and accumulated into
5-second chunks that are queued to a transcription worker thread, so the
capture loop never blocks on model inference.
"""

from __future__ import annotations

from datetime import datetime, timezone
import math
import os
from queue import Empty, Full, Queue
import signal
import struct
import subprocess
import tempfile
import threading
import time
from typing import Any

from voice_py_common import (
    ShutdownSignal,
    emit,
    emit_best_effort,
    ensure_cuda_ld_path,
    extract_words,
    load_whisper_model,
)

RATE = 32000
BYTES_S = 2  # signed 16-bit mono
LEVEL_SECS = 0.10  # VU update interval
CHUNK_SECS = 5  # transcription window
LEVEL_BYTES = int(RATE * BYTES_S * LEVEL_SECS)
CHUNK_BYTES = RATE * BYTES_S * CHUNK_SECS
SOX_TIMEOUT_SECS = 15

MIC_SOURCE = os.getenv("VOICE_MIC_SOURCE", "alsa_input.usb-UC03_UC03-00.mono-fallback")


def rms_norm(data: bytes) -> float:
    """Compute normalized RMS energy in [0.0, 1.0] for little-endian s16le PCM."""
    n = len(data) // 2
    if n == 0:
        return 0.0
    samples = struct.unpack(f"<{n}h", data[: n * 2])
    return min(1.0, math.sqrt(sum(s * s for s in samples) / n) / 32768.0)


def load_model() -> Any:
    return load_whisper_model(on_status=lambda msg: emit({"type": "status", "msg": msg}))


class _ResourceTracker:
    """Tracks in-flight temp WAVs and active sox processes for guaranteed cleanup."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._wavs: set[str] = set()
        self._sox_procs: set[subprocess.Popen[bytes]] = set()

    def add_wav(self, path: str) -> None:
        with self._lock:
            self._wavs.add(path)

    def discard_wav(self, path: str) -> None:
        with self._lock:
            self._wavs.discard(path)

    def add_sox(self, proc: subprocess.Popen[bytes]) -> None:
        with self._lock:
            self._sox_procs.add(proc)

    def discard_sox(self, proc: subprocess.Popen[bytes]) -> None:
        with self._lock:
            self._sox_procs.discard(proc)

    def cleanup_all(self) -> None:
        with self._lock:
            procs = list(self._sox_procs)
            wavs = list(self._wavs)
            self._sox_procs.clear()
            self._wavs.clear()
        for proc in procs:
            _terminate_process(proc)
        for path in wavs:
            try:
                os.unlink(path)
            except OSError:
                pass


def transcription_worker(
    q: Queue[bytes | None],
    model: Any,
    stop_event: threading.Event,
    tracker: _ResourceTracker,
) -> None:
    """Drain raw-PCM chunks from q, transcribe each, emit utterance JSON."""
    while not stop_event.is_set():
        try:
            raw = q.get(timeout=0.2)
        except Empty:
            continue
        if raw is None:
            q.task_done()
            break
        wav: str | None = None
        sox_proc: subprocess.Popen[bytes] | None = None
        try:
            with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f:
                wav = f.name
            tracker.add_wav(wav)
            sox_proc = subprocess.Popen(
                [
                    "sox",
                    "-t",
                    "raw",
                    "-r",
                    str(RATE),
                    "-e",
                    "signed",
                    "-b",
                    "16",
                    "-c",
                    "1",
                    "-",
                    wav,
                ],
                stdin=subprocess.PIPE,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            tracker.add_sox(sox_proc)
            sox_proc.communicate(input=raw, timeout=SOX_TIMEOUT_SECS)
            if sox_proc.returncode != 0:
                continue
            segs, _ = model.transcribe(
                wav,
                beam_size=5,
                language="en",
                word_timestamps=True,
                vad_filter=True,
            )
            plain, timed, words = extract_words(segs)
            if plain:
                emit_best_effort(
                    {
                        "type": "utterance",
                        "text": " ".join(plain),
                        "timed": " ".join(timed),
                        "words": words,
                        "ts": datetime.now(timezone.utc).isoformat(),
                    }
                )
        except Exception as exc:
            emit_best_effort({"type": "status", "msg": f"trans error: {exc}"})
        finally:
            if sox_proc is not None:
                _terminate_process(sox_proc)
                tracker.discard_sox(sox_proc)
            if wav:
                try:
                    os.unlink(wav)
                except OSError:
                    pass
                tracker.discard_wav(wav)
            q.task_done()


def _terminate_process(proc: subprocess.Popen[bytes]) -> None:
    try:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=2)
    except OSError:
        pass
    for stream in (proc.stdin, proc.stdout):
        if stream:
            try:
                stream.close()
            except OSError:
                pass


def main() -> None:
    ensure_cuda_ld_path()
    model = load_model()
    stop_event = threading.Event()
    tracker = _ResourceTracker()
    q: Queue[bytes | None] = Queue(maxsize=4)

    worker = threading.Thread(
        target=transcription_worker,
        args=(q, model, stop_event, tracker),
        daemon=True,
    )
    worker.start()

    parec = subprocess.Popen(
        [
            "parec",
            f"--device={MIC_SOURCE}",
            "--format=s16le",
            f"--rate={RATE}",
            "--channels=1",
            "--raw",
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    emit({"type": "status", "msg": "Recording"})

    # Signal handler raises ShutdownSignal so blocking reads unwind cleanly
    # without ever touching locks or Popen from inside a POSIX signal handler.
    def _handle_signal(*_: Any) -> None:
        raise ShutdownSignal()

    signal.signal(signal.SIGINT, _handle_signal)
    signal.signal(signal.SIGTERM, _handle_signal)

    buf = bytearray()
    lvl_buf = bytearray()
    last_lvl = time.monotonic()

    try:
        assert parec.stdout is not None
        while not stop_event.is_set():
            chunk = parec.stdout.read(LEVEL_BYTES)
            if not chunk:
                break
            buf.extend(chunk)
            lvl_buf.extend(chunk)

            now = time.monotonic()
            if now - last_lvl >= LEVEL_SECS:
                emit({"type": "level", "rms": rms_norm(bytes(lvl_buf))})
                lvl_buf.clear()
                last_lvl = now

            if len(buf) >= CHUNK_BYTES:
                raw = bytes(buf)
                buf.clear()
                try:
                    q.put_nowait(raw)
                except Full:
                    emit({"type": "status", "msg": "Queue full — skipping chunk"})
    except (KeyboardInterrupt, ShutdownSignal, BrokenPipeError):
        pass
    finally:
        stop_event.set()
        _terminate_process(parec)
        try:
            q.put_nowait(None)
        except Full:
            pass
        worker.join(timeout=2)
        tracker.cleanup_all()
        emit_best_effort({"type": "done"})


if __name__ == "__main__":
    main()
