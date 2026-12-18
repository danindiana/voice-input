"""Automated regression tests for Python helpers, legacy scripts, diagrams, and voice-input.sh."""

from __future__ import annotations

import io
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

import pytest

REPO_ROOT = Path(__file__).resolve().parent.parent
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))
DIAGRAMS_DIR = REPO_ROOT / "diagrams"
if str(DIAGRAMS_DIR) not in sys.path:
    sys.path.insert(0, str(DIAGRAMS_DIR))

import ambient  # noqa: E402
import ambient_infer  # noqa: E402
import gen_diagrams  # noqa: E402
import transcribe  # noqa: E402
import voice_py_common  # noqa: E402


class _FakeWord:
    def __init__(self, word: str, start: float, end: float, probability: float) -> None:
        self.word = word
        self.start = start
        self.end = end
        self.probability = probability


class _FakeSegment:
    def __init__(self, text: str, words: list[_FakeWord]) -> None:
        self.text = text
        self.words = words


class _FakeModel:
    def __init__(self, segments: list[_FakeSegment]) -> None:
        self.segments = segments
        self.calls = 0

    def transcribe(self, wav_path: str, **kwargs: object) -> tuple[list[_FakeSegment], None]:
        self.calls += 1
        return self.segments, None


def test_voice_py_common_sanitization_and_numeric_bounds() -> None:
    assert voice_py_common.clamp_prob(float("nan")) == 0.0
    assert voice_py_common.clamp_prob(float("inf")) == 0.0
    assert voice_py_common.clamp_prob(-0.5) == 0.0
    assert voice_py_common.clamp_prob(1.5) == 1.0
    assert voice_py_common.clamp_prob(0.75) == 0.75

    raw, ansi = voice_py_common.sup_time(float("nan"))
    assert raw == "⁰·⁰ˢ"
    assert "\033[2m" in ansi
    assert voice_py_common.sup_time(-5.0)[0] == "⁰·⁰ˢ"
    assert voice_py_common.sup_time(12.3)[0] == "¹²·³ˢ"

    hostile = "\x1b[31mhello\x1b[0m\x1b]0;pwn\x07\x1bPdcs\x1b\\\u009b2J\u009d0;c1\u009c\u202e\r\n\x00world\x07\x1b]0;unterminated"
    clean = voice_py_common.sanitize_terminal_text(hostile)
    assert clean == "hello  world"
    assert "\x1b" not in clean
    assert "\x00" not in clean
    assert "\u202e" not in clean
    assert "unterminated" not in clean

    assert voice_py_common.validate_model_name("large-v3") == "large-v3"
    assert voice_py_common.validate_model_name("medium.en") == "medium.en"
    for bad_model in ("", "../evil", "/etc/passwd", "-rf", "a..b"):
        with pytest.raises(ValueError):
            voice_py_common.validate_model_name(bad_model)


def test_is_safe_temp_wav_rejects_outside_tmp_symlinks_and_non_wav(tmp_path: Path) -> None:
    # File outside system temp dir (use repo README)
    assert not voice_py_common.is_safe_temp_wav(str(REPO_ROOT / "README.md"))

    # Regular .wav inside system temp dir -> allowed
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f:
        temp_wav = Path(f.name)
    try:
        assert voice_py_common.is_safe_temp_wav(str(temp_wav))

        # Symlink inside system temp dir pointing to a .wav -> rejected
        link_wav = temp_wav.with_name(temp_wav.stem + "-link.wav")
        link_wav.symlink_to(temp_wav)
        try:
            assert not voice_py_common.is_safe_temp_wav(str(link_wav))
        finally:
            link_wav.unlink(missing_ok=True)
    finally:
        temp_wav.unlink(missing_ok=True)

    # Non-.wav inside system temp dir -> rejected
    with tempfile.NamedTemporaryFile(suffix=".txt", delete=False) as f:
        temp_txt = Path(f.name)
    try:
        assert not voice_py_common.is_safe_temp_wav(str(temp_txt))
    finally:
        temp_txt.unlink(missing_ok=True)


def test_ambient_infer_never_deletes_unapproved_files(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    model = _FakeModel(
        [_FakeSegment("hello", [_FakeWord(" hello", 0.1, 0.5, 0.95)])]
    )

    # 1. File inside temp dir with default unlink_temp=False MUST NOT be deleted
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f:
        f.write(b"RIFF")
        temp_wav = Path(f.name)
    try:
        ambient_infer.transcribe_wav(str(temp_wav), model, unlink_temp=False)
        assert temp_wav.exists(), "default mode must never delete input file"

        # 2. With unlink_temp=True, validated temp .wav IS deleted
        ambient_infer.transcribe_wav(str(temp_wav), model, unlink_temp=True)
        assert not temp_wav.exists(), "explicit --unlink-temp should delete temp .wav"
    finally:
        temp_wav.unlink(missing_ok=True)

    # 3. Non-.wav file in temp dir MUST NOT be deleted even with unlink_temp=True
    with tempfile.NamedTemporaryFile(suffix=".txt", delete=False) as f:
        f.write(b"keep me")
        temp_txt = Path(f.name)
    try:
        ambient_infer.transcribe_wav(str(temp_txt), model, unlink_temp=True)
        assert temp_txt.exists(), "non-.wav file must never be deleted"
    finally:
        temp_txt.unlink(missing_ok=True)

    # 4. File outside system temp dir MUST NOT be deleted even with unlink_temp=True
    outside_wav = REPO_ROOT / ".pytest-keep-check.wav"
    outside_wav.write_bytes(b"keep me")
    try:
        ambient_infer.transcribe_wav(str(outside_wav), model, unlink_temp=True)
        assert outside_wav.exists(), "file outside temp dir must never be deleted"
    finally:
        outside_wav.unlink(missing_ok=True)

    # 5. Failed transcription MUST NOT delete temp .wav even with unlink_temp=True
    class _FailingModel:
        def transcribe(self, wav_path: str, **kwargs: object) -> None:
            raise RuntimeError("cuda oom")

    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f:
        f.write(b"RIFF")
        err_wav = Path(f.name)
    try:
        ambient_infer.transcribe_wav(str(err_wav), _FailingModel(), unlink_temp=True)
        assert err_wav.exists(), "failed transcription must preserve temp wav"
    finally:
        err_wav.unlink(missing_ok=True)

    out_lines = [json.loads(line) for line in capsys.readouterr().out.splitlines() if line]
    assert any(msg.get("type") == "utterance" and msg.get("text") == "hello" for msg in out_lines)


def test_ambient_infer_handles_broken_pipe_cleanly(monkeypatch: pytest.MonkeyPatch) -> None:
    fake_model = _FakeModel([])
    monkeypatch.setattr(ambient_infer, "load_model", lambda: fake_model)
    monkeypatch.setattr(sys, "stdin", io.StringIO(""))

    calls = 0

    def _broken_emit(obj: dict[str, object]) -> None:
        nonlocal calls
        calls += 1
        if obj.get("type") == "done":
            raise BrokenPipeError("broken stdout")

    monkeypatch.setattr(voice_py_common, "emit", _broken_emit)
    monkeypatch.setattr(ambient_infer, "emit", _broken_emit)
    # Must exit cleanly without propagating BrokenPipeError from finally
    ambient_infer.main([])
    assert calls >= 1


def test_ambient_infer_main_emits_done_once(monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
    fake_model = _FakeModel([])
    monkeypatch.setattr(ambient_infer, "load_model", lambda: fake_model)
    monkeypatch.setattr(sys, "stdin", io.StringIO(""))
    ambient_infer.main([])
    lines = [json.loads(line) for line in capsys.readouterr().out.splitlines() if line]
    done_events = [evt for evt in lines if evt.get("type") == "done"]
    assert len(done_events) == 1


def test_ambient_rms_norm_edge_cases() -> None:
    assert ambient.rms_norm(b"") == 0.0
    assert ambient.rms_norm(b"\x00") == 0.0  # odd single byte
    assert ambient.rms_norm(struct.pack("<4h", 0, 0, 0, 0)) == 0.0
    assert math.isclose(ambient.rms_norm(struct.pack("<2h", -32768, -32768)), 1.0, rel_tol=1e-6)
    assert math.isclose(ambient.rms_norm(struct.pack("<2h", 16384, -16384)), 0.5, rel_tol=1e-6)


def test_transcribe_single_pass_fancy_and_sanitization(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setattr(transcribe.time, "sleep", lambda _: None)
    model = _FakeModel(
        [
            _FakeSegment(
                "hello world",
                [
                    _FakeWord("\x1b[31mhello\x07", 0.2, 0.5, float("nan")),
                    _FakeWord("world\n", 0.6, 1.0, 0.96),
                ],
            )
        ]
    )
    plain_file = tmp_path / "plain.txt"
    dual_file = tmp_path / "dual.txt"

    timed, plain = transcribe.fancy_transcribe(
        "dummy.wav",
        model,
        write_plain=plain_file,
        write_dual=dual_file,
    )
    assert model.calls == 1, "fancy_transcribe must run Whisper in a single pass"
    assert plain == ["hello", "world"]
    assert len(timed) == 2
    assert plain_file.read_text(encoding="utf-8") == "hello world"
    dual_lines = dual_file.read_text(encoding="utf-8").splitlines()
    assert dual_lines[1] == "hello world"

    assert transcribe.display_width("hello") == 5
    assert transcribe.display_width("日本語") == 6
    assert transcribe.display_width("e\u0301") == 1

    rendered = capsys.readouterr().out
    assert "\x07" not in rendered
    assert "hello" in rendered and "world" in rendered
    # Verify placeholder steps back (\033[{back}D) before scrambling
    assert "\033[2m_____\033[0m" in rendered


def test_diagrams_generator_lists_and_validates_all_specs(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    rc = gen_diagrams.main(["--list"])
    assert rc == 0
    names = [n for n in capsys.readouterr().out.splitlines() if n.strip()]
    assert len(names) == 30

    assert gen_diagrams.main(["--only", "nonexistent_diagram"]) == 1

    rc = gen_diagrams.main(["--dot-only", "--only", "infer_01_model_pipeline", "--out-dir", str(tmp_path)])
    assert rc == 0
    dot_text = (tmp_path / "infer_01_model_pipeline.dot").read_text(encoding="utf-8")
    assert 'fontcolor="#ff1493"' in dot_text
    assert dot_text.count('fillcolor="#0a001a"') >= 1
    assert 'color="#ff1493" fillcolor="#0a001a"' not in dot_text


def test_voice_input_sh_cli_validation() -> None:
    script = str(REPO_ROOT / "voice-input.sh")

    help_res = subprocess.run([script, "--help"], capture_output=True, text=True, check=False)
    assert help_res.returncode == 0
    assert "USAGE" in help_res.stdout

    for bad_args in [
        ["--unknown-flag"],
        ["--db"],
        ["--db", ""],
        ["--db="],
        ["--model"],
        ["--model", ""],
        ["--model="],
        ["--model", "../etc/passwd"],
        ["--model", "-rf"],
    ]:
        res = subprocess.run([script, *bad_args], capture_output=True, text=True, check=False)
        assert res.returncode != 0, f"voice-input.sh must reject {bad_args}"
