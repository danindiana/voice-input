"""Transcription pipeline diagram specs (infer_01..infer_05)."""

from __future__ import annotations

from palette import (
    BG,
    BG2,
    BG3,
    BG4,
    BG5,
    BLUE,
    CYAN,
    GREEN,
    LIME,
    MAGENTA,
    ORANGE,
    PINK,
    RED,
    VIOLET,
    WHITE,
    YELLOW,
)

DIAGRAMS: dict[str, str] = {
    "infer_01_model_pipeline": f"""
digraph {{
    bgcolor="{BG}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]
    rankdir=LR

    wav   [label="WAV file\\n32kHz mono" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    mel   [label="Log-Mel\\nSpectrogram\\n(80 bins)" fillcolor="#001520" color="{BLUE}" fontcolor="{BLUE}"]
    enc   [label="Whisper\\nEncoder\\n(transformer)" fillcolor="#0a001a" color="{VIOLET}" fontcolor="{VIOLET}"]
    dec   [label="Whisper\\nDecoder\\n(autoregressive)" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    tok   [label="Token\\nsequence" fillcolor="#0a001a" color="{PINK}" fontcolor="{PINK}"]
    text  [label="Text\\nsegments + words\\n+ timestamps + prob" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]

    wav -> mel  [label="librosa/av" color="{CYAN}"]
    mel -> enc  [label="float16\\nCUDA" color="{VIOLET}"]
    enc -> dec  [label="key-value cache" color="{MAGENTA}"]
    dec -> tok  [label="beam_size=5" color="{PINK}"]
    tok -> text [label="detokenize" color="{GREEN}"]
}}
""",
    "infer_02_cuda_layers": f"""
digraph {{
    bgcolor="{BG2}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]
    rankdir=BT

    vram [label="NVIDIA VRAM\\n~1.5GB (medium model)\\nRTX 3060 + RTX 3080" fillcolor="#0a0000" color="{RED}" fontcolor="{RED}"]
    cuda [label="CUDA 12 runtime\\nlibcublas.so.12\\n(/usr/lib/ollama/)" fillcolor="#1a0000" color="{ORANGE}" fontcolor="{ORANGE}"]
    ct2  [label="ctranslate2\\n(fast inference engine)" fillcolor="#1a0010" color="{PINK}" fontcolor="{PINK}"]
    fw   [label="faster-whisper\\n(Python wrapper)" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    py   [label="transcribe.py\\nWhisperModel('medium', device='cuda',\\ncompute_type='float16')" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]

    vram -> cuda [color="{RED}"]
    cuda -> ct2  [color="{ORANGE}"]
    ct2  -> fw   [color="{PINK}"]
    fw   -> py   [color="{MAGENTA}"]
}}
""",
    "infer_03_segment_struct": f"""
digraph {{
    bgcolor="{BG3}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    seg  [label="Segment\\n────────────────\\n.start  float\\n.end    float\\n.text   str\\n.words  list[Word]" shape=record fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    word [label="Word\\n────────────────\\n.start       float\\n.end         float\\n.word        str\\n.probability float (0-1)" shape=record fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]

    prob_hi  [label="prob ≥ 0.92\\n→ bright white" shape=box fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    prob_mid [label="0.75 ≤ prob < 0.92\\n→ normal" shape=box fillcolor="#0d0d0d" color="{WHITE}" fontcolor="{WHITE}"]
    prob_unc [label="0.50 ≤ prob < 0.75\\n→ yellow" shape=box fillcolor="#1a1a00" color="{YELLOW}" fontcolor="{YELLOW}"]
    prob_lo  [label="prob < 0.50\\n→ red" shape=box fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]

    seg -> word    [label="1:N" color="{MAGENTA}"]
    word -> prob_hi [label=".probability" color="{GREEN}"]
    word -> prob_mid [color="{WHITE}"]
    word -> prob_unc [color="{YELLOW}"]
    word -> prob_lo  [color="{RED}"]
}}
""",
    "infer_04_faster_whisper": f"""
digraph {{
    bgcolor="{BG4}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    load  [label="WhisperModel('medium',\\n  device='cuda',\\n  compute_type='float16')\\n→ loads to VRAM once" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    call  [label="model.transcribe(\\n  wav_path,\\n  beam_size=5,\\n  language='en',\\n  word_timestamps=True\\n)" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    gen   [label="generator yields\\nSegment objects\\n(streaming — not buffered)" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    loop  [label="for segment in segments:\\n  for word in segment.words:" fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]
    out   [label="animate_word()\\nor print()" fillcolor="#1a001a" color="{PINK}" fontcolor="{PINK}"]

    load -> call [label="call transcribe()" color="{CYAN}"]
    call -> gen  [label="returns generator" color="{GREEN}"]
    gen  -> loop [label="iterate" color="{LIME}"]
    loop -> out  [color="{PINK}"]
}}
""",
    "infer_05_model_loading": f"""
digraph {{
    bgcolor="{BG5}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    inv   [label="transcribe.py invoked" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    cache [label="~/.cache/huggingface/\\nhub/models--Systran--\\nfaster-whisper-medium\\n(~1.5 GB)" shape=cylinder fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    chk   [label="Already cached?" shape=diamond fillcolor="#0d0d0d" color="{YELLOW}" fontcolor="{YELLOW}"]
    dl    [label="Download from\\nHuggingFace Hub\\n(first run only)" fillcolor="#1a0a00" color="{ORANGE}" fontcolor="{ORANGE}"]
    vram  [label="Load into VRAM\\nfloat16\\n~1.5GB" fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]
    ready [label="Model ready\\n→ transcribe()" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]

    inv -> chk    [color="{CYAN}"]
    chk -> dl     [label="no" color="{ORANGE}"]
    chk -> vram   [label="yes" color="{GREEN}"]
    dl  -> cache  [label="save" color="{ORANGE}"]
    cache -> vram [color="{RED}"]
    vram -> ready [color="{GREEN}"]
}}
""",
}
