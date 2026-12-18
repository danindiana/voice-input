"""Aggregated Graphviz diagram specifications for voice-input."""

from __future__ import annotations

from specs.animation import DIAGRAMS as ANIMATION_DIAGRAMS
from specs.audio import DIAGRAMS as AUDIO_DIAGRAMS
from specs.inference import DIAGRAMS as INFERENCE_DIAGRAMS
from specs.output import DIAGRAMS as OUTPUT_DIAGRAMS
from specs.process import DIAGRAMS as PROCESS_DIAGRAMS
from specs.system import DIAGRAMS as SYSTEM_DIAGRAMS

ALL_DIAGRAMS: dict[str, str] = {
    **SYSTEM_DIAGRAMS,
    **AUDIO_DIAGRAMS,
    **PROCESS_DIAGRAMS,
    **INFERENCE_DIAGRAMS,
    **OUTPUT_DIAGRAMS,
    **ANIMATION_DIAGRAMS,
}
