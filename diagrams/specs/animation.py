"""Animation renderer diagram specs (anim_01..anim_05)."""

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
    PINK,
    RED,
    TEAL,
    WHITE,
    YELLOW,
)

DIAGRAMS: dict[str, str] = {
    "anim_01_word_state_machine": f"""
digraph {{
    bgcolor="{BG}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled shape=oval penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    WAIT    [label="WAITING\\nfor model" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    PH      [label="PLACEHOLDER\\n___ printed" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    SCRAM   [label="SCRAMBLING\\nframes = int((1-prob)×10)" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    SNAP    [label="SNAPPED\\nreal word printed" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]
    ADV     [label="ADVANCE\\ncursor left behind\\nto next word" fillcolor="#001520" color="{TEAL}" fontcolor="{TEAL}"]

    WAIT  -> PH    [label="word yielded\\nfrom generator" color="{CYAN}"]
    PH    -> SCRAM [label="animate_word()" color="{MAGENTA}"]
    SCRAM -> SCRAM [label="next frame\\n(0.035s sleep)" color="{MAGENTA}"]
    SCRAM -> SNAP  [label="frames exhausted" color="{GREEN}"]
    SNAP  -> ADV   [label="cursor stays\\npast word" color="{TEAL}"]
    ADV   -> WAIT  [label="next word" color="{CYAN}"]
}}
""",
    "anim_02_scramble_loop": f"""
digraph {{
    bgcolor="{BG2}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    calc  [label="frames = max(1, int((1 - prob) × 10))\\n\\nexample:\\nprob=0.95 → frames=0 → max → 1\\nprob=0.50 → frames=5\\nprob=0.10 → frames=9" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    back  [label="back = width + len(ts_raw) + 1\\n(columns to step back)" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    loop  [label="for _ in range(frames):" fillcolor="#001a00" color="{GREEN}" fontcolor="{GREEN}"]
    rand  [label="scrambled = random chars\\n(len == width)" fillcolor="#001a00" color="{LIME}" fontcolor="{LIME}"]
    write [label="write: dim scrambled + ts + space\\n+ \\\\033[backD  ← cursor left back cols" fillcolor="#001a00" color="{TEAL}" fontcolor="{TEAL}"]
    sleep [label="sleep 0.035s" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    final [label="write: color + real_word + ts + space\\n(no cursor left — advance normally)" fillcolor="#001500" color="{YELLOW}" fontcolor="{YELLOW}"]

    calc  -> back  [color="{CYAN}"]
    back  -> loop  [color="{MAGENTA}"]
    loop  -> rand  [color="{GREEN}"]
    rand  -> write [color="{LIME}"]
    write -> sleep [color="{TEAL}"]
    sleep -> loop  [label="next frame" color="{DIM}"]
    loop  -> final [label="done" color="{YELLOW}"]
}}
""",
    "anim_03_cursor_positioning": f"""
digraph {{
    bgcolor="{BG3}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    ph    [label="placeholder written:\\n___¹²·³ˢ \\n(width + ts + space = back cols)" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    cur_a [label="cursor at position A\\n(after placeholder)" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    frame [label="write scramble:\\nxyz¹²·³ˢ \\n+ \\\\033[backD" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    cur_b [label="cursor steps LEFT back cols\\n→ back at position A-back\\n= start of placeholder" fillcolor="#0a001a" color="{PINK}" fontcolor="{PINK}"]
    final [label="write real word:\\nword¹²·³ˢ \\n(no cursor-left)" fillcolor="#001500" color="{GREEN}" fontcolor="{GREEN}"]
    cur_c [label="cursor at A\\n(after word+ts+space)\\n= correct position for\\nnext word" fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]

    bad   [label="OLD: \\\\033[s / \\\\033[u\\ncursor save/restore\\nFAILS silently in tmux,\\nVTE terminals" shape=note fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]

    ph    -> cur_a [color="{CYAN}"]
    cur_a -> frame [color="{MAGENTA}"]
    frame -> cur_b [color="{PINK}"]
    cur_b -> frame [label="next frame" color="{MAGENTA}"]
    cur_b -> final [label="all frames done" color="{GREEN}"]
    final -> cur_c [color="{LIME}"]
    bad   -> frame [label="replaced by" color="{RED}" style=dashed]
}}
""",
    "anim_04_confidence_colors": f"""
digraph {{
    bgcolor="{BG4}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=11 style=filled penwidth=2]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    fn   [label="word_color(prob)" shape=box fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    p92  [label="prob ≥ 0.92\\n\\\\033[97m\\nbright white" shape=box fillcolor="#1a1a1a" color="#e0e0e0" fontcolor="#e0e0e0"]
    p75  [label="prob ≥ 0.75\\n\\\\033[0m\\nnormal" shape=box fillcolor="#0d0d0d" color="{WHITE}" fontcolor="{WHITE}"]
    p50  [label="prob ≥ 0.50\\n\\\\033[33m\\nyellow" shape=box fillcolor="#1a1a00" color="{YELLOW}" fontcolor="{YELLOW}"]
    plo  [label="prob < 0.50\\n\\\\033[31m\\nred" shape=box fillcolor="#1a0000" color="{RED}" fontcolor="{RED}"]

    fn -> p92 [label="high confidence" color="#e0e0e0"]
    fn -> p75 [label="medium-high" color="{WHITE}"]
    fn -> p50 [label="uncertain" color="{YELLOW}"]
    fn -> plo [label="low confidence" color="{RED}"]

    frames [label="scramble frames:\\nhigh prob → fewer (min 1)\\nlow prob  → more (max 9)" shape=note fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    frames -> fn [style=dashed color="{MAGENTA}" label="also affects"]
}}
""",
    "anim_05_terminal_render": f"""
digraph {{
    bgcolor="{BG5}" fontname="monospace" fontcolor="{WHITE}"
    node [fontname="monospace" fontsize=10 style=filled penwidth=2 shape=box]
    edge [fontname="monospace" fontsize=9 penwidth=1.5]

    seg   [label="Segment arrives\\nfrom generator\\n(streaming — not waiting for all)" fillcolor="#001520" color="{CYAN}" fontcolor="{CYAN}"]
    wrap  [label="col + len(w) + 12 > 100?\\n→ \\\\n + reset col=0" shape=diamond fillcolor="#0d0d0d" color="{ORANGE}" fontcolor="{ORANGE}"]
    ph    [label="write placeholder:\\n\\\\033[2m____\\\\033[0m¹²·³ˢ " fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]
    anim  [label="animate_word(w, prob, start)\\n→ scramble frames\\n→ cursor-left\\n→ snap to real word" fillcolor="#0a001a" color="{MAGENTA}" fontcolor="{MAGENTA}"]
    adv   [label="col += len(w) + len(ts_raw) + 1" fillcolor="#001500" color="{LIME}" fontcolor="{LIME}"]
    nl    [label="sys.stdout.write('\\\\n')\\nat end of all segments" fillcolor="#0d0d0d" color="{DIM}" fontcolor="{DIM}"]

    seg  -> wrap [color="{CYAN}"]
    wrap -> ph   [label="no wrap" color="{DIM}"]
    wrap -> ph   [label="wrap: \\\\n first" color="{ORANGE}"]
    ph   -> anim [color="{MAGENTA}"]
    anim -> adv  [color="{LIME}"]
    adv  -> seg  [label="next word" color="{CYAN}"]
    adv  -> nl   [label="all done" color="{DIM}"]
}}
""",
}
