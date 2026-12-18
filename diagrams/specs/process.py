"""Process control diagram specs (proc_01..proc_05)."""

from __future__ import annotations

from palette import (
    BG,
    BG2,
    BG3,
    BG4,
    BG5,
    CYAN,
    DIM,
    GREEN,
    LIME,
    MAGENTA,
    ORANGE,
    RED,
    TEAL,
    VIOLET,
    WHITE,
    YELLOW,
)

DIAGRAMS: dict[str, str] = {
    "proc_01_process_tree": f"""
digraph {{
    bgcolor="{BG}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    shell  [label="zsh / bash\\n(user's shell)" fillcolor="#0a000a" color="{VIOLET}" fontcolor="{VIOLET}"]
    main   [label="voice-input.sh\\n(MAIN_PID=$$)" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    parec  [label="parec\\n(PAREC_PID)\\nwrites raw PCM" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    timer  [label="( sleep 65; kill... )\\n(TIMER_PID)\\nsubshell background" fillcolor="#1a0a00" color="{ORANGE}" fontcolor="{ORANGE}"]
    beep   [label="paplay\\n(background &)\\nbeep tones" fillcolor="#0a0a0a" color="{TEAL}" fontcolor="{TEAL}"]
    py     [label="python3 transcribe.py\\n(inline, waits)" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]

    shell -> main  [color="{VIOLET}"]
    main  -> parec [label="& (background)" color="{GREEN}"]
    main  -> timer [label="& (background)" color="{ORANGE}"]
    main  -> beep  [label="& (fire-forget)" color="{TEAL}"]
    main  -> py    [label="waits for exit" color="{MAGENTA}"]
}}
""",
    "proc_02_signal_flow": f"""
digraph {{
    bgcolor="{BG2}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    enter  [label="User presses Enter\\n(read < /dev/tty)" shape=parallelogram fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    timer  [label="65s timer fires\\n(background subshell)" shape=box fillcolor="#1a0a00" color="{ORANGE}" fontcolor="{ORANGE}"]

    kill_p [label="kill PAREC_PID" shape=box fillcolor="#0d0d0d" color="{RED}" fontcolor="{RED}"]
    usr1   [label="kill -USR1 MAIN_PID" shape=box fillcolor="#0d0d0d" color="{RED}" fontcolor="{RED}"]
    trap   [label="trap 'true' USR1\\n(interrupts read)" shape=box fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]

    read_unblock [label="read unblocked" shape=diamond fillcolor="#0d0d0d" color="{YELLOW}" fontcolor="{YELLOW}"]
    kill_t [label="kill TIMER_PID\\nkill PAREC_PID\\nwait PAREC_PID" shape=box fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    cont   [label="Continue to sox + transcribe" shape=oval fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]

    enter -> read_unblock [color="{CYAN}" label="direct"]
    timer -> kill_p       [color="{ORANGE}"]
    timer -> usr1         [color="{ORANGE}"]
    usr1  -> trap         [color="{RED}"]
    trap  -> read_unblock [color="{GREEN}" label="via signal"]
    read_unblock -> kill_t [color="{YELLOW}"]
    kill_t -> cont         [color="{LIME}"]
}}
""",
    "proc_03_state_machine": f"""
digraph {{
    bgcolor="{BG3}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=11 style=filled shape=oval penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    IDLE   [label="IDLE" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    REC    [label="RECORDING" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    STOP   [label="STOPPING" fillcolor="#1a0a00" color="{ORANGE}" fontcolor="{ORANGE}"]
    CONV   [label="CONVERTING\\n(sox)" fillcolor="#0a001a" color="{VIOLET}" fontcolor="{VIOLET}"]
    INFER  [label="INFERRING\\n(GPU)" fillcolor="#1a0020" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    OUT    [label="OUTPUT" fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]
    DONE   [label="DONE / EXIT" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]

    IDLE  -> REC   [label="voice-input runs\\nparec + timer started\\nbeep(480Hz)" color="{CYAN}"]
    REC   -> STOP  [label="Enter pressed\\nOR 65s USR1" color="{ORANGE}"]
    STOP  -> CONV  [label="parec killed\\ntimer killed\\nbeep(880Hz)" color="{VIOLET}"]
    CONV  -> INFER [label="WAV written" color="{MAGENTA}"]
    INFER -> OUT   [label="transcript ready" color="{LIME}"]
    OUT   -> DONE  [label="type / clip / print" color="{DIM}"]
}}
""",
    "proc_04_timer_logic": f"""
digraph {{
    bgcolor="{BG4}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    start  [label="parec & (PAREC_PID)\\ntimer subshell & (TIMER_PID)\\ntrap 'true' USR1" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    read   [label="read -r _ < /dev/tty\\n(blocks here)" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    path_e [label="Enter key\\n(read returns)" shape=diamond fillcolor="#0d0d0d" color="{YELLOW}" fontcolor="{YELLOW}"]
    path_t [label="65s elapsed:\\nkill PAREC_PID\\nkill -USR1 MAIN_PID\\n(read interrupted)" shape=diamond fillcolor="#0d0d0d" color="{ORANGE}" fontcolor="{ORANGE}"]
    cleanup [label="trap - USR1\\nkill TIMER_PID\\nkill PAREC_PID\\nwait PAREC_PID" fillcolor="#001a00" color="{LIME}" fontcolor="{LIME}"]

    start -> read    [color="{CYAN}"]
    read  -> path_e  [label="Enter" color="{YELLOW}"]
    read  -> path_t  [label="USR1 signal" color="{ORANGE}"]
    path_e -> cleanup [color="{LIME}"]
    path_t -> cleanup [color="{LIME}"]
}}
""",
    "proc_05_cleanup": f"""
digraph {{
    bgcolor="{BG5}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    trap_exit [label="trap cleanup EXIT\\n(registered at startup)" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    fn_clean  [label="cleanup()\\n  rm -f TMPRAW\\n  rm -f TMPWAV" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]

    normal [label="Normal exit\\n(text output done)" shape=oval fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]
    err    [label="set -euo pipefail\\n(any error exits)" shape=oval fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]
    sig    [label="SIGINT / SIGTERM\\n(Ctrl+C)" shape=oval fillcolor="#1a0a00" color="{ORANGE}" fontcolor="{ORANGE}"]

    cleanup_run [label="cleanup() runs\\n→ temp files deleted" shape=box fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]

    normal -> cleanup_run [color="{LIME}"]
    err    -> cleanup_run [color="{RED}"]
    sig    -> cleanup_run [color="{ORANGE}"]
    trap_exit -> fn_clean [label="registered to" color="{CYAN}" style=dashed]
    fn_clean  -> cleanup_run [label="executes" color="{GREEN}" style=dashed]
}}
""",
}
