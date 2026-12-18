"""Overall system architecture diagram specs (sys_01..sys_05)."""

from __future__ import annotations

from palette import (
    BG,
    BG2,
    BG3,
    BG4,
    BG5,
    BLUE,
    CYAN,
    DIM,
    GREEN,
    LIME,
    MAGENTA,
    ORANGE,
    PINK,
    RED,
    TEAL,
    VIOLET,
    WHITE,
    YELLOW,
)

DIAGRAMS: dict[str, str] = {
    "sys_01_block": f"""
digraph {{
    bgcolor="{BG}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=11 style=filled shape=box penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5 color="{DIM}"]
    rankdir=LR

    UC03   [label="UC03 USB\\nHeadset" fillcolor="#1a1a2e" fontcolor="{CYAN}" color="{CYAN}"]
    script [label="voice-input.sh" fillcolor="#1a1a2e" fontcolor="{GREEN}" color="{GREEN}"]
    py     [label="transcribe.py" fillcolor="#1a1a2e" fontcolor="{MAGENTA}" color="{MAGENTA}"]
    gpu    [label="NVIDIA GPU\\n(faster-whisper)" fillcolor="#1a1a2e" fontcolor="{YELLOW}" color="{YELLOW}"]
    out    [label="Output\\ntype / clip / print" fillcolor="#1a1a2e" fontcolor="{ORANGE}" color="{ORANGE}"]

    UC03   -> script [label="32kHz PCM" color="{CYAN}"]
    script -> py     [label="WAV file" color="{GREEN}"]
    py     -> gpu    [label="float16 inference" color="{MAGENTA}"]
    gpu    -> py     [label="segments + words" color="{YELLOW}"]
    py     -> script [label="transcript" color="{MAGENTA}"]
    script -> out    [label="text" color="{ORANGE}"]
}}
""",
    "sys_02_dataflow": f"""
digraph {{
    bgcolor="{BG2}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]
    rankdir=TB

    subgraph cluster_capture {{
        bgcolor="#0a0a0a" color="{CYAN}" label="Audio Capture" fontcolor="{CYAN}" penwidth=2
        mic  [label="Mic Input\\n32kHz mono" shape=parallelogram fillcolor="#0d1b2a" color="{CYAN}" fontcolor="{CYAN}"]
        raw  [label="/tmp/voice-*.raw\\nraw s16le PCM" shape=cylinder fillcolor="#0d1b2a" color="{CYAN}" fontcolor="{TEAL}"]
        wav  [label="/tmp/voice-*.wav\\nstandard WAV" shape=cylinder fillcolor="#0d1b2a" color="{CYAN}" fontcolor="{TEAL}"]
    }}

    subgraph cluster_infer {{
        bgcolor="#0a0a0a" color="{MAGENTA}" label="Inference" fontcolor="{MAGENTA}" penwidth=2
        model [label="faster-whisper\\nmedium float16" shape=box fillcolor="#1a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
        segs  [label="Segments +\\nWord timestamps" shape=note fillcolor="#1a001a" color="{MAGENTA}" fontcolor="{PINK}"]
    }}

    subgraph cluster_out {{
        bgcolor="#0a0a0a" color="{GREEN}" label="Output" fontcolor="{GREEN}" penwidth=2
        text  [label="Plain text" shape=box fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
        anim  [label="Animated\\nterminal render" shape=box fillcolor="#001a00" color="{GREEN}" fontcolor="{LIME}"]
    }}

    mic -> raw  [label="parec" color="{CYAN}"]
    raw -> wav  [label="sox" color="{CYAN}"]
    wav -> model [label="transcribe.py" color="{MAGENTA}"]
    model -> segs [color="{MAGENTA}"]
    segs -> text [label="--no-fancy" color="{GREEN}"]
    segs -> anim [label="--fancy" color="{LIME}"]
}}
""",
    "sys_03_layers": f"""
digraph {{
    bgcolor="{BG3}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5 color="{DIM}" style=dashed]
    rankdir=BT

    hw  [label="Hardware Layer\\nUC03 USB · NVIDIA RTX 3060/3080" fillcolor="#0a0015" color="{VIOLET}" fontcolor="{VIOLET}"]
    os  [label="OS / Kernel Layer\\nALSA · PipeWire · CUDA Driver" fillcolor="#00000f" color="{BLUE}" fontcolor="{BLUE}"]
    rt  [label="Runtime Layer\\nBash · Python 3.13 · LD_LIBRARY_PATH" fillcolor="#001020" color="{CYAN}" fontcolor="{CYAN}"]
    ml  [label="ML Layer\\nfaster-whisper · ctranslate2 · Whisper medium" fillcolor="#0a0020" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    app [label="Application Layer\\nvoice-input.sh · transcribe.py" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]
    ux  [label="UX Layer\\nTerminal · xdotool · xclip · Beep feedback" fillcolor="#150000" color="{ORANGE}" fontcolor="{ORANGE}"]

    hw -> os  [color="{VIOLET}"]
    os -> rt  [color="{BLUE}"]
    rt -> ml  [color="{CYAN}"]
    ml -> app [color="{MAGENTA}"]
    app -> ux [color="{GREEN}"]
}}
""",
    "sys_04_user_interaction": f"""
digraph {{
    bgcolor="{BG4}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    start  [label="Run\\nvoice-input" shape=oval fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    beep1  [label="Low beep\\n(recording starts)" shape=box fillcolor="#0d0d0d" color="{CYAN}" fontcolor="{CYAN}"]
    speak  [label="User speaks" shape=parallelogram fillcolor="#0d0d0d" color="{YELLOW}" fontcolor="{YELLOW}"]
    enter  [label="Press Enter\\nor 65s timeout" shape=diamond fillcolor="#0d0d0d" color="{ORANGE}" fontcolor="{ORANGE}"]
    beep2  [label="High beep\\n(stopped)" shape=box fillcolor="#0d0d0d" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    wait   [label="Transcribing...\\n(GPU inference)" shape=box fillcolor="#0d0d0d" color="{MAGENTA}" fontcolor="{PINK}"]
    result [label="Text output\\nprint / clip / type" shape=oval fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]

    start -> beep1 [color="{GREEN}"]
    beep1 -> speak [color="{CYAN}"]
    speak -> enter [color="{YELLOW}"]
    enter -> beep2 [color="{ORANGE}"]
    beep2 -> wait  [color="{MAGENTA}"]
    wait  -> result [color="{LIME}"]
}}
""",
    "sys_05_component_dep": f"""
digraph {{
    bgcolor="{BG5}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled shape=component penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    vi  [label="voice-input.sh" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    tr  [label="transcribe.py" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    fw  [label="faster-whisper" fillcolor="#1a0a00" color="{ORANGE}" fontcolor="{ORANGE}"]
    ct  [label="ctranslate2" fillcolor="#001a1a" color="{CYAN}" fontcolor="{CYAN}"]
    par [label="parec" fillcolor="#0a0a0a" color="{BLUE}" fontcolor="{BLUE}"]
    sox [label="sox" fillcolor="#0a0a0a" color="{BLUE}" fontcolor="{BLUE}"]
    xdo [label="xdotool" fillcolor="#0a0a0a" color="{YELLOW}" fontcolor="{YELLOW}"]
    xcl [label="xclip" fillcolor="#0a0a0a" color="{YELLOW}" fontcolor="{YELLOW}"]
    pap [label="paplay" fillcolor="#0a0a0a" color="{TEAL}" fontcolor="{TEAL}"]
    cu  [label="libcublas.so.12\\n(/usr/lib/ollama)" fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]

    vi -> par [color="{BLUE}" label="capture"]
    vi -> sox [color="{BLUE}" label="convert"]
    vi -> tr  [color="{MAGENTA}" label="invoke"]
    vi -> xdo [color="{YELLOW}" label="type mode"]
    vi -> xcl [color="{YELLOW}" label="clip mode"]
    vi -> pap [color="{TEAL}" label="beeps"]
    tr -> fw  [color="{ORANGE}" label="import"]
    fw -> ct  [color="{CYAN}" label="backend"]
    ct -> cu  [color="{RED}" label="CUDA"]
}}
""",
}
