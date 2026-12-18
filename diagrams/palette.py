"""Dark-neon color palette and Graphviz renderer for voice-input diagrams."""

from __future__ import annotations

from pathlib import Path
import re
import shutil
import subprocess

BG = "#0d0d0d"
BG2 = "#111827"
BG3 = "#0a0a1a"
BG4 = "#0f0f0f"
BG5 = "#080818"

CYAN = "#00ffff"
GREEN = "#39ff14"
MAGENTA = "#ff00ff"
YELLOW = "#ffff00"
ORANGE = "#ff6600"
PINK = "#ff1493"
BLUE = "#00aaff"
LIME = "#ccff00"
VIOLET = "#9900ff"
TEAL = "#00ffcc"
RED = "#ff2244"
WHITE = "#e0e0e0"
DIM = "#555555"
EDGE = "#333333"

_SAFE_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")


def render_diagram(
    name: str,
    dot_src: str,
    out_dir: Path,
    formats: tuple[str, ...] = ("png", "svg"),
) -> None:
    """Write `<name>.dot` and render requested formats via Graphviz `dot`."""
    if not _SAFE_NAME_RE.match(name) or ".." in name:
        raise ValueError(f"invalid diagram name: {name!r}")
    if formats and shutil.which("dot") is None:
        raise RuntimeError("Graphviz 'dot' binary not found in PATH")

    resolved_dir = out_dir.resolve()
    resolved_dir.mkdir(parents=True, exist_ok=True)
    dot_path = resolved_dir / f"{name}.dot"
    dot_path.write_text(dot_src, encoding="utf-8")

    for fmt in formats:
        out_path = resolved_dir / f"{name}.{fmt}"
        extra = ["-Gdpi=150"] if fmt == "png" else []
        subprocess.run(
            ["dot", f"-T{fmt}", *extra, str(dot_path), "-o", str(out_path)],
            check=True,
            timeout=30,
        )
