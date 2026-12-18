#!/usr/bin/env python3
"""
Transcribe a WAV file using faster-whisper (GPU if available, CPU fallback).

Usage:
    transcribe.py <wav_file>                              # plain text to stdout
    transcribe.py <wav_file> --fancy                      # animated word-by-word render
    transcribe.py <wav_file> --dual                       # timed line + plain line
    transcribe.py <wav_file> --fancy --write-plain FILE   # animate + write plain in one pass
    transcribe.py <wav_file> --fancy --write-dual FILE    # animate + write dual in one pass
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import random
import shutil
import string
import sys
import time
from typing import Any
import unicodedata

from voice_py_common import (
    clamp_prob,
    load_whisper_model,
    sanitize_terminal_text,
    sup_time,
)

# Characters used during scramble animation
SCRAMBLE = string.ascii_lowercase + string.digits + "!?#@$%&*"


def display_width(text: str) -> int:
    """Approximate terminal column width (handles combining marks and wide CJK)."""
    width = 0
    for ch in text:
        if unicodedata.combining(ch):
            continue
        eaw = unicodedata.east_asian_width(ch)
        width += 2 if eaw in ("W", "F") else 1
    return width


def word_color(prob: float) -> str:
    p = clamp_prob(prob)
    if p >= 0.92:
        return "\033[97m"  # bright white — high confidence
    if p >= 0.75:
        return "\033[0m"  # normal
    if p >= 0.50:
        return "\033[33m"  # yellow — uncertain
    return "\033[31m"  # red — low confidence


def animate_word(word: str, prob: float, start: float, *, delay: float = 0.035) -> None:
    """
    Print a single word with scramble-to-resolve animation.
    Uses \\033[{N}D (cursor-left) to overwrite in place — compatible with
    terminals that don't implement cursor save/restore (\\033[s/u).
    Number of scramble frames scales with (1 - probability).
    """
    clean_word = sanitize_terminal_text(word)
    if not clean_word:
        return
    p = clamp_prob(prob)
    frames = max(1, int((1.0 - p) * 10))
    ts_raw, ts_ansi = sup_time(start)
    color = word_color(p)
    width = max(1, display_width(clean_word))
    back = width + display_width(ts_raw) + 1

    # Write placeholder underscores and step back so scramble frames overwrite in place.
    sys.stdout.write(f"\033[2m{'_' * width}\033[0m{ts_ansi} \033[{back}D")
    sys.stdout.flush()

    for _ in range(frames):
        scrambled = "".join(random.choice(SCRAMBLE) for _ in range(width))
        sys.stdout.write(f"\033[2m{scrambled}\033[0m{ts_ansi} \033[{back}D")
        sys.stdout.flush()
        if delay > 0:
            time.sleep(delay)

    # Final: write real word then advance cursor (no cursor-left)
    sys.stdout.write(f"{color}{clean_word}\033[0m{ts_ansi} ")
    sys.stdout.flush()


def fancy_transcribe(
    wav_path: str,
    model: Any,
    *,
    write_plain: Path | None = None,
    write_dual: Path | None = None,
) -> tuple[list[str], list[str]]:
    """Stream words to terminal with per-word probability animation in a single pass."""
    segments, _ = model.transcribe(
        wav_path,
        beam_size=5,
        language="en",
        word_timestamps=True,
    )

    max_cols = max(20, shutil.get_terminal_size((80, 24)).columns)
    col = 0
    plain: list[str] = []
    timed: list[str] = []
    try:
        for segment in segments:
            for word in getattr(segment, "words", None) or []:
                w = sanitize_terminal_text(getattr(word, "word", "")).strip()
                if not w:
                    continue

                ts_raw, _ = sup_time(word.start)
                word_cols = max(1, display_width(w)) + display_width(ts_raw) + 1
                if col > 0 and col + word_cols >= max_cols:
                    sys.stdout.write("\n")
                    col = 0

                animate_word(w, word.probability, word.start)
                col += word_cols
                plain.append(w)
                timed.append(f"{w}{ts_raw}")
    finally:
        sys.stdout.write("\033[0m\n")
        sys.stdout.flush()

    if write_plain is not None:
        write_plain.write_text(" ".join(plain), encoding="utf-8")
    if write_dual is not None:
        write_dual.write_text(f"{' '.join(timed)}\n{' '.join(plain)}\n", encoding="utf-8")
    return timed, plain


def plain_transcribe(wav_path: str, model: Any) -> str:
    segments, _ = model.transcribe(wav_path, beam_size=5, language="en")
    text = " ".join(
        sanitize_terminal_text(seg.text).strip()
        for seg in segments
        if sanitize_terminal_text(seg.text).strip()
    )
    print(text)
    return text


def dual_transcribe(wav_path: str, model: Any) -> tuple[str, str]:
    """Print two lines: words with superscript timestamps, then plain words."""
    segments, _ = model.transcribe(
        wav_path,
        beam_size=5,
        language="en",
        word_timestamps=True,
    )
    timed, plain = [], []
    for segment in segments:
        for word in getattr(segment, "words", None) or []:
            w = sanitize_terminal_text(getattr(word, "word", "")).strip()
            if not w:
                continue
            ts_raw, _ = sup_time(word.start)
            timed.append(f"{w}{ts_raw}")
            plain.append(w)
    timed_line = " ".join(timed)
    plain_line = " ".join(plain)
    print(timed_line)
    print(plain_line)
    return timed_line, plain_line


def load_model(model_size: str | None = None) -> Any:
    return load_whisper_model(
        model_size=model_size or os.getenv("VOICE_WHISPER_MODEL", "large-v3"),
        on_status=lambda msg: print(f"[transcribe] {msg}", file=sys.stderr),
    )


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Transcribe a WAV file using faster-whisper."
    )
    parser.add_argument("wav_file", help="Path to input WAV file")
    parser.add_argument("--fancy", action="store_true", help="Animated word-by-word render")
    parser.add_argument("--dual", action="store_true", help="Print timed line then plain line")
    parser.add_argument(
        "--write-plain",
        type=Path,
        default=None,
        help="When using --fancy, also write plain text to this file in a single pass",
    )
    parser.add_argument(
        "--write-dual",
        type=Path,
        default=None,
        help="When using --fancy, also write dual output to this file in a single pass",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> None:
    args = parse_args(argv)
    wav_path = Path(args.wav_file)
    if not wav_path.is_file():
        print(f"[transcribe] Error: file not found: {args.wav_file}", file=sys.stderr)
        sys.exit(1)

    model = load_model()

    if args.fancy:
        fancy_transcribe(
            str(wav_path),
            model,
            write_plain=args.write_plain,
            write_dual=args.write_dual,
        )
    elif args.dual:
        dual_transcribe(str(wav_path), model)
    else:
        plain_transcribe(str(wav_path), model)


if __name__ == "__main__":
    main()
