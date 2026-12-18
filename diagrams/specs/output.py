"""Output dispatch diagram specs (out_01..out_05)."""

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
    PINK,
    TEAL,
    VIOLET,
    WHITE,
    YELLOW,
)

DIAGRAMS: dict[str, str] = {
    "out_01_dispatch": f"""
digraph {{
    bgcolor="{BG}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    args  [label="CLI args parsed\\n--print / --clip / (default)" shape=parallelogram fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    fancy [label="FANCY flag\\n--no-fancy?" shape=diamond fillcolor="#0d0d0d" color="{VIOLET}" fontcolor="{VIOLET}"]

    f_print [label="fancy_transcribe()\\nstream animation\\n→ exit" shape=box fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    p_text  [label="plain_transcribe()\\nTEXT=capture stdout" shape=box fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]

    mode  [label="MODE switch\\ntype / clip / print" shape=diamond fillcolor="#0d0d0d" color="{YELLOW}" fontcolor="{YELLOW}"]
    type_ [label="xdotool type\\n--clearmodifiers\\n--delay 20" shape=box fillcolor="#001520" color="{BLUE}" fontcolor="{BLUE}"]
    clip  [label="echo -n | xclip\\n-selection clipboard" shape=box fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]
    print [label="echo TEXT\\n→ stdout" shape=box fillcolor="#001520" color="{LIME}" fontcolor="{LIME}"]

    args  -> fancy  [color="{CYAN}"]
    fancy -> f_print [label="fancy + print" color="{MAGENTA}"]
    fancy -> p_text  [label="no-fancy OR clip/type" color="{GREEN}"]
    p_text -> mode   [color="{YELLOW}"]
    mode  -> type_   [label="type" color="{BLUE}"]
    mode  -> clip    [label="clip" color="{TEAL}"]
    mode  -> print   [label="print" color="{LIME}"]
}}
""",
    "out_02_fancy_vs_plain": f"""
digraph {{
    bgcolor="{BG2}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    subgraph cluster_fancy {{
        bgcolor="#050515" color="{MAGENTA}" label="fancy mode (default)" fontcolor="{MAGENTA}" penwidth=2
        fw_f  [label="word_timestamps=True" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
        anim  [label="animate_word()\\nscramble → resolve\\n+ confidence color\\n+ dim timestamp" fillcolor="#0a001a" color="{PINK}" fontcolor="{PINK}"]
        stream [label="streams live to tty\\n(no capture into $())" fillcolor="#0a001a" color="{VIOLET}" fontcolor="{VIOLET}"]
    }}

    subgraph cluster_plain {{
        bgcolor="#051505" color="{GREEN}" label="--no-fancy mode" fontcolor="{GREEN}" penwidth=2
        fw_p  [label="word_timestamps=False\\n(faster)" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]
        join  [label="' '.join(seg.text)" fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]
        cap   [label="captured into TEXT\\nfor dispatch" fillcolor="#001500" color="{TEAL}" fontcolor="{TEAL}"]
    }}

    fw_f -> anim   [color="{MAGENTA}"]
    anim -> stream [color="{PINK}"]
    fw_p -> join   [color="{GREEN}"]
    join -> cap    [color="{LIME}"]
}}
""",
    "out_03_xdotool": f"""
digraph {{
    bgcolor="{BG3}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    text  [label="TEXT variable\\n(plain transcript)" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    sleep [label="sleep 0.1\\n(focus settle time)" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    xdo   [label="xdotool type\\n  --clearmodifiers\\n  --delay 20\\n  'TEXT'" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    win   [label="Active X11 window\\n(whatever has focus)" fillcolor="#001520" color="{BLUE}" fontcolor="{BLUE}"]
    typed [label="Text appears\\nas if typed by keyboard" shape=parallelogram fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]

    note  [label="use case: type into\\nClaude Code prompt\\nwithout copy-paste" shape=note fillcolor="#0a0a0a" color="{DIM}" fontcolor="{DIM}"]

    text -> sleep [color="{CYAN}"]
    sleep -> xdo  [color="{GREEN}"]
    xdo -> win    [label="X11 fake key events" color="{BLUE}"]
    win -> typed  [color="{LIME}"]
    note -> xdo   [style=dashed color="{DIM}"]
}}
""",
    "out_04_clipboard": f"""
digraph {{
    bgcolor="{BG4}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    text  [label="TEXT variable" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    xcl   [label="echo -n TEXT\\n| xclip -selection clipboard" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    cb    [label="X11 CLIPBOARD\\nbuffer" shape=cylinder fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]
    msg   [label="'Copied to clipboard.'\\n→ stderr" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]

    paste [label="Ctrl+Shift+V\\n(terminal paste)\\nor Ctrl+V (other apps)" shape=parallelogram fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]
    dest  [label="Target app\\n(Claude Code, editor, etc.)" shape=parallelogram fillcolor="#001520" color="{BLUE}" fontcolor="{BLUE}"]

    text -> xcl   [color="{CYAN}"]
    xcl  -> cb    [label="write" color="{GREEN}"]
    xcl  -> msg   [color="{DIM}"]
    cb   -> paste [label="user pastes" color="{TEAL}"]
    paste -> dest [color="{BLUE}"]
}}
""",
    "out_05_end_to_end": f"""
digraph {{
    bgcolor="{BG5}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=9 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=8 penwidth=1.5]
    rankdir=LR

    UC03  [label="UC03\\nMic" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    parec [label="parec\\n32kHz" fillcolor="#001520" color="{BLUE}" fontcolor="{BLUE}"]
    raw   [label=".raw\\nPCM" shape=cylinder fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    sox   [label="sox\\nconvert" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    wav   [label=".wav" shape=cylinder fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    fw    [label="faster-\\nwhisper\\nGPU" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]

    fancy_out [label="animated\\nterminal" fillcolor="#0a001a" color="{PINK}" fontcolor="{PINK}"]
    plain_out [label="TEXT\\nstring" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]

    type_ [label="xdotool\\ntype" fillcolor="#001520" color="{YELLOW}" fontcolor="{YELLOW}"]
    clip  [label="xclip\\nclipboard" fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]
    print [label="stdout\\nprint" fillcolor="#001520" color="{LIME}" fontcolor="{LIME}"]

    UC03 -> parec -> raw -> sox -> wav -> fw
    fw -> fancy_out [label="--fancy" color="{PINK}"]
    fw -> plain_out [label="--no-fancy" color="{GREEN}"]
    plain_out -> type_  [label="(default)" color="{YELLOW}"]
    plain_out -> clip   [label="--clip" color="{TEAL}"]
    plain_out -> print  [label="--print\\n--no-fancy" color="{LIME}"]
    fancy_out -> print  [label="--print" color="{MAGENTA}"]
}}
""",
}
