#!/usr/bin/env python3
"""
Generate voice-input architecture diagrams as PNG + SVG.
Dark background, neon color schemes.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import sys

DIAGRAMS_DIR = Path(__file__).resolve().parent
if str(DIAGRAMS_DIR) not in sys.path:
    sys.path.insert(0, str(DIAGRAMS_DIR))

from palette import render_diagram  # noqa: E402
from specs import ALL_DIAGRAMS  # noqa: E402


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Generate voice-input Graphviz diagrams.")
    parser.add_argument(
        "--list",
        action="store_true",
        help="List all diagram names and exit",
    )
    parser.add_argument(
        "--only",
        action="append",
        default=[],
        help="Render only the specified diagram name(s) (repeatable)",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=DIAGRAMS_DIR,
        help="Output directory for .dot/.png/.svg files",
    )
    parser.add_argument(
        "--dot-only",
        action="store_true",
        help="Write .dot files without invoking Graphviz",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)

    if args.list:
        for name in ALL_DIAGRAMS:
            print(name)
        return 0

    selected = list(ALL_DIAGRAMS.keys())
    if args.only:
        unknown = [n for n in args.only if n not in ALL_DIAGRAMS]
        if unknown:
            print(f"Unknown diagram(s): {', '.join(unknown)}", file=sys.stderr)
            return 1
        selected = args.only

    formats = () if args.dot_only else ("png", "svg")
    for name in selected:
        render_diagram(name, ALL_DIAGRAMS[name], args.out_dir, formats=formats)
        print(f"  ✓ {name}")

    print(f"\nDiagrams written to {args.out_dir}/")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
