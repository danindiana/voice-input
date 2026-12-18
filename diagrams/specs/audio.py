"""Audio capture diagram specs (audio_01..audio_05)."""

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
    "audio_01_device_chain": f"""
digraph {{
    bgcolor="{BG}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]
    rankdir=LR

    mic  [label="UC03 USB Mic\\nvendor e4b7:0812" shape=box fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    alsa [label="ALSA\\ncard 3" shape=box fillcolor="#001520" color="{BLUE}" fontcolor="{BLUE}"]
    pw   [label="PipeWire\\naudio server" shape=box fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]
    pa   [label="PulseAudio\\ncompat layer" shape=box fillcolor="#001520" color="{VIOLET}" fontcolor="{VIOLET}"]
    src  [label="PW source\\nalsa_input.usb-UC03_UC03-00\\n.mono-fallback" shape=box fillcolor="#001520" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    parec [label="parec\\n--format=s16le\\n--rate=32000\\n--channels=1" shape=box fillcolor="#001520" color="{GREEN}" fontcolor="{GREEN}"]

    mic -> alsa  [label="USB audio" color="{CYAN}"]
    alsa -> pw   [label="kernel driver" color="{BLUE}"]
    pw   -> pa   [label="compat bridge" color="{TEAL}"]
    pa   -> src  [color="{VIOLET}"]
    src  -> parec [label="PCM stream" color="{GREEN}"]
}}
""",
    "audio_02_pipewire_routing": f"""
digraph {{
    bgcolor="{BG2}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    subgraph cluster_hw {{
        bgcolor="#050515" color="{BLUE}" label="Hardware" fontcolor="{BLUE}" penwidth=2
        uc03in  [label="UC03 In\\n32kHz mono" fillcolor="#00001a" color="{BLUE}" fontcolor="{BLUE}"]
        uc03out [label="UC03 Out\\nstereo playback" fillcolor="#00001a" color="{TEAL}" fontcolor="{TEAL}"]
        mobo    [label="Motherboard\\naudio (ignored)" fillcolor="#00001a" color="{DIM}" fontcolor="{DIM}"]
    }}

    subgraph cluster_pw {{
        bgcolor="#050515" color="{MAGENTA}" label="PipeWire Nodes" fontcolor="{MAGENTA}" penwidth=2
        src  [label="source\\nmono-fallback" fillcolor="#0a000a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
        sink [label="sink\\nanalog-stereo" fillcolor="#0a000a" color="{PINK}" fontcolor="{PINK}"]
        mon  [label="monitor\\n(loopback — disabled)" fillcolor="#0a000a" color="{DIM}" fontcolor="{DIM}"]
    }}

    subgraph cluster_cfg {{
        bgcolor="#050515" color="{GREEN}" label="WirePlumber Config" fontcolor="{GREEN}" penwidth=2
        wp [label="51-default-audio.conf\\ndefault source: mono-fallback\\ndefault sink: analog-stereo" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]
    }}

    uc03in  -> src  [color="{MAGENTA}"]
    uc03out -> sink [color="{PINK}"]
    mobo    -> mon  [color="{DIM}" style=dashed]
    wp      -> src  [label="set default" color="{GREEN}" style=dashed]
    wp      -> sink [label="set default" color="{GREEN}" style=dashed]
}}
""",
    "audio_03_sample_rate": f"""
digraph {{
    bgcolor="{BG3}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]
    rankdir=LR

    uc03  [label="UC03 native\\n32000 Hz" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    pw32  [label="PipeWire\\n32kHz passthrough" fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]
    parec [label="parec\\n--rate=32000" fillcolor="#001520" color="{GREEN}" fontcolor="{GREEN}"]
    sox   [label="sox convert\\n-r 32000 -e signed\\n-b 16 -c 1" fillcolor="#001520" color="{LIME}" fontcolor="{LIME}"]
    wav   [label="WAV\\n32kHz mono s16le" fillcolor="#001520" color="{YELLOW}" fontcolor="{YELLOW}"]
    fw    [label="faster-whisper\\nnative 32kHz support\\n(no internal resample)" fillcolor="#001520" color="{MAGENTA}" fontcolor="{MAGENTA}"]

    uc03  -> pw32  [label="USB audio\\n32kHz" color="{CYAN}"]
    pw32  -> parec [label="PCM stream" color="{TEAL}"]
    parec -> sox   [label="raw s16le\\n32kHz" color="{GREEN}"]
    sox   -> wav   [label="write" color="{LIME}"]
    wav   -> fw    [label="transcribe" color="{YELLOW}"]

    bad [label="WRONG: --rate=16000\\n→ PipeWire resampler\\n→ near-silence (RMS ~0.0005)" shape=note fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]
    bad -> parec [label="avoided" color="{RED}" style=dashed]
}}
""",
    "audio_04_raw_wav_conversion": f"""
digraph {{
    bgcolor="{BG4}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    parec [label="parec\\n(background process)" shape=box fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    raw   [label="/tmp/voice-XXXXXX.raw\\nraw s16le PCM\\n(no header)" shape=cylinder fillcolor="#0d0d1a" color="{BLUE}" fontcolor="{BLUE}"]
    kill  [label="parec exits\\n(Enter or timeout)" shape=diamond fillcolor="#0d0d0d" color="{ORANGE}" fontcolor="{ORANGE}"]
    sox   [label="sox convert\\n(after clean exit)" shape=box fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    wav   [label="/tmp/voice-XXXXXX.wav\\nvalid WAV with header" shape=cylinder fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]

    old1  [label="OLD: parec | sox pipeline\\n(pipe to WAV directly)" shape=note fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]
    old2  [label="Problem: killing pipeline\\nleft WAV header incomplete\\n→ corrupt file" shape=note fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]

    parec -> raw  [label="write raw bytes" color="{CYAN}"]
    raw -> kill   [color="{DIM}" style=dashed]
    kill -> sox   [label="then convert" color="{GREEN}"]
    sox -> wav    [color="{LIME}"]
    old1 -> old2  [color="{RED}" style=dashed]
}}
""",
    "audio_05_timing_buffer": f"""
digraph {{
    bgcolor="{BG5}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    t0   [label="t=0s\\nvoice-input runs\\nparec starts" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    rec  [label="t=0..65s\\nRecording window\\n32kHz × 2 bytes × N sec\\n= up to 4.0 MB raw" fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]
    ent  [label="Enter pressed\\n(any time 0..65s)" shape=diamond fillcolor="#0d0d0d" color="{ORANGE}" fontcolor="{ORANGE}"]
    t65  [label="t=65s\\nTimer fires USR1\\nparec killed" fillcolor="#0d0d0d" color="{RED}" fontcolor="{RED}"]
    conv [label="sox conversion\\n~10-50ms" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    infer [label="GPU inference\\n1-5s typical\\n(model already loaded)" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]

    t0 -> rec   [color="{CYAN}"]
    rec -> ent  [label="if user presses Enter" color="{ORANGE}"]
    rec -> t65  [label="if no input" color="{RED}"]
    ent -> conv [color="{GREEN}"]
    t65 -> conv [color="{GREEN}"]
    conv -> infer [color="{MAGENTA}"]
}}
""",
}
