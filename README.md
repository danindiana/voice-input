# voice-input

```
██╗   ██╗ ██████╗ ██╗ ██████╗███████╗
██║   ██║██╔═══██╗██║██╔════╝██╔════╝
██║   ██║██║   ██║██║██║     █████╗  
╚██╗ ██╔╝██║   ██║██║██║     ██╔══╝  
 ╚████╔╝ ╚██████╔╝██║╚██████╗███████╗
  ╚═══╝   ╚═════╝ ╚═╝ ╚═════╝╚══════╝
██╗███╗   ██╗██████╗ ██╗   ██╗████████╗
██║████╗  ██║██╔══██╗██║   ██║╚══██╔══╝
██║██╔██╗ ██║██████╔╝██║   ██║   ██║   
██║██║╚██╗██║██╔═══╝ ██║   ██║   ██║   
██║██║ ╚████║██║     ╚██████╔╝   ██║   
╚═╝╚═╝  ╚═══╝╚═╝      ╚═════╝   ╚═╝   
  speak  ▸  whisper.cpp + cuda  ▸  type  ·  pure rust  ·  no python
```

<p align="center">
  <img src="voice-input-logo.png" alt="voice-input logo" width="400"/>
</p>

Push-to-talk speech-to-text for Linux terminals. Captures mic input, transcribes locally via [whisper-rs](https://github.com/tazz4843/whisper-rs) (whisper.cpp bindings with CUDA), and outputs text by typing into the active window, copying to clipboard, printing to stdout, or running a continuous ambient TUI.

Pure Rust — no Python, no subprocess, no venv. One binary.

Built for and tested on: Ubuntu/Debian, PipeWire audio, NVIDIA GPU (optional), UC03 USB headset.

---

## Quickstart

**New here? Run the setup wizard first:**
```bash
voice-wizard
```
It checks your system, walks you through the four modes, and builds the exact command to run.

**Or jump straight in:**
```bash
voice-input --mode type                       # speak → transcribe → typed into active window
voice-input --mode clip --auto-stop           # hands-free: stops automatically on silence
voice-input --mode print --lang auto          # auto-detect spoken language
voice-input --mode ambient --db ~/notes.db    # continuous live TUI + SQLite history viewer
```

Press **Enter** to stop recording (or pass `--auto-stop` for hands-free silence detection; max 65 seconds).
A live VU meter & elapsed timer appear on stderr during recording.
Low beep (480 Hz) = recording started. High beep (880 Hz) = stopped, transcribing.

---

## Requirements

### Hardware
- USB headset or microphone (tested: UC03 USB, native rate 32 kHz)
- NVIDIA GPU with CUDA — optional; whisper-rs falls back to CPU automatically

### System packages
```bash
sudo apt install libxdo-dev
```

| Package | Purpose |
|---------|---------|
| `libxdo-dev` | Build-time dep for enigo (X11 keyboard simulation) |

> **Not needed:** sox, parec, xdotool, xclip, paplay, Python, pip — all replaced by Rust crates.

### Rust
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

### Whisper model (GGML format)
```bash
mkdir -p ~/.cache/whisper
# Download ggml-large-v3.bin (~3.1 GB) — one-time setup
# From https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin
wget -P ~/.cache/whisper/ https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin
```

> **Note:** This is GGML format — different from HuggingFace safetensors used by faster-whisper.
> Other sizes: `ggml-medium.bin`, `ggml-small.bin`, `ggml-base.bin`

### CUDA (optional)
Requires CUDA 13.0:
```bash
ls /usr/local/cuda-13.0/bin/nvcc   # confirm nvcc present
```
If absent, whisper-rs compiles and runs on CPU with no code changes.

---

## Build

```bash
cd ~/Documents/claude_creations/voice-input/voice-ambient
cargo build --release
```

Outputs (in `target/release/`):

| Binary | Purpose |
|--------|---------|
| `voice-input` | Push-to-talk CLI — all four modes |
| `voice-ambient` | Continuous ambient TUI (spawned by `--mode ambient`) |
| `voice-wizard` | 5-page interactive setup wizard |
| `audio-test` | Device enumeration and capture validation |

**Put binaries on PATH (symlinks):**
```bash
sudo ln -sf "$(pwd)/target/release/voice-input"   /usr/local/bin/voice-input
sudo ln -sf "$(pwd)/target/release/voice-ambient"  /usr/local/bin/voice-ambient
sudo ln -sf "$(pwd)/target/release/voice-wizard"   /usr/local/bin/voice-wizard
```

---

## Modes

### `--mode type` (default)
Records speech, transcribes, then types into whichever window has focus (via `wtype`/`ydotool` on Wayland, `enigo` on X11).

```bash
voice-input --mode type
voice-input --mode type --submit         # also sends Return after typing (auto-submit)
voice-input --mode type --auto-stop      # stop automatically after trailing silence
voice-input --mode type --silence-ms 1200 --auto-stop
```

### `--mode clip`
Records speech, transcribes, copies result to clipboard (`wl-copy` / `xclip` / `xsel` / `arboard`).
```bash
voice-input --mode clip
# then Ctrl+Shift+V to paste
```

### `--mode print`
Records speech, transcribes, prints to stdout.
```bash
voice-input --mode print
text=$(voice-input --mode print --lang auto)   # capture in a variable
```

### `--mode ambient`
Spawns the `voice-ambient` TUI — keeps the mic open and transcribes continuously.
```bash
voice-input --mode ambient
voice-input --mode ambient --db ~/transcripts.db   # with SQLite logging & History tab
voice-input --mode ambient --no-save               # disable plain-text auto-save
voice-ambient --db ~/transcripts.db --history      # start directly on the History tab
```

---

## Language, Model & Persistent Config

Default model: `large-v3`. Default language: `en`. Override per-invocation:
```bash
voice-input --mode print --model medium          # faster, ~1.5 GB
voice-input --mode print --model small           # very fast, ~500 MB
voice-input --mode print --model-path /path/to/custom.bin
voice-input --mode print --lang auto             # auto-detect language (or es, fr, de, ja, zh, …)
```

Precedence: **CLI flags > environment (`VOICE_WHISPER_MODEL`, `VOICE_WHISPER_LANG`) > `~/.config/voice-input/config.toml` > defaults**.

Persistent config (`~/.config/voice-input/config.toml`, also writable via `[S] Save defaults` in `voice-wizard`):
```toml
mode = "type"
model = "large-v3"
language = "en"
auto_stop = false
silence_ms = 1500
submit = false
no_save = false
# db = "/home/you/.local/share/voice-input/sessions.db"
```
Boolean config defaults can be overridden per run with `--no-auto-stop`, `--no-submit`, and `--save`.

Model path convention: `~/.cache/whisper/ggml-<model>.bin`

GPU → CPU fallback is automatic. If CUDA init fails for any reason (GPU absent, OOM, driver contention), whisper-rs retries on CPU.

---

## Ambient Mode

`voice-input --mode ambient` opens a full-screen TUI:

```
┌● REC  voice-input : ambient  00:05:23──────────────────────────┐
│▁▂▄▆▇▇▆▄▃▂▁▁▁▂▃▄▅▆▇▆▅▄▃▂▁▁▁▁▂▃▄▅▅▄▃▂▁▁▁▁▁▁▁▁▂▃▄▅▆▇▇▆▅▄▃▂▁▁▁▁│
│████████████████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░         │
├───────────────────────────────────────────────────────────────────┤
│ 14:32:01 hello world how are you doing today                      │
│ 14:32:08 i think we should implement this feature                 │
│ 14:32:16 that way we can test it properly                         │
├───────────────────────────────────────────────────────────────────┤
│ Recording  │  words: 47  utt: 8  │  DB: off  │  q / Ctrl-C: stop │
└───────────────────────────────────────────────────────────────────┘
```

- Waveform sparkline + RMS level gauge (green → yellow → red)
- Word-wrapped transcript waterfall (CJK/emoji display-width aware) with hanging timestamp indent; lines fade cyan → white → gray → dark-gray as they age
- Header displays live telemetry badge (`GPU/CPU · model · sample rate · lang`) and `Live` / `History` tab switcher
- **Keybindings:**
  - `Space` / `p` — pause / resume capture (`⏸ PAUSED`)
  - `↑` / `↓` / `PgUp` / `PgDn` / `Home` / `End` — scroll transcript (or browse sessions & scroll utterances on History tab)
  - `/` — live case-insensitive transcript search (`Enter` apply, `Esc` clear, `Ctrl-U` clear query)
  - `y` / `Y` — copy focused utterance / full visible transcript (or selected session on History tab) with toast feedback
  - `Tab` — toggle between `Live` and SQLite `History` tabs (`r` refreshes History)
  - `t` — cycle color theme (persisted)
  - `?` — toggle help overlay
  - `q` / `Esc` / `Ctrl-C` — quit cleanly

**Plain-text auto-save** (on by default):
```
~/.local/share/voice-input/transcripts/YYYY-MM-DD_HH-MM-SS.txt
```
Each line: `[HH:MM:SS] transcribed text`

**SQLite session logging** (`--db <path>`):
```bash
voice-input --mode ambient --db ~/transcripts.db
```
Schema:
```sql
sessions   (id, started_at, ended_at)
utterances (id, session_id, recorded_at, text, word_count)
```
Query:
```bash
sqlite3 ~/transcripts.db "SELECT recorded_at, text FROM utterances ORDER BY id DESC LIMIT 10;"
```

---

## Setup Wizard

`voice-wizard` is an interactive 5-page ratatui TUI that guides first-time setup:

1. **Welcome** — program overview and mode descriptions
2. **System Check** — GPU/CUDA, whisper model (respecting `config.toml`), audio device, binary health (`r` to re-check live)
3. **Mode Select** — pick type / print / clip / ambient with arrow keys
4. **Options** — toggle per-mode flags (`--submit`, `--auto-stop`, `--lang`, `--model` with installed size badge, inline `--model-path` editor, `--no-save`, `--db`); live command preview
5. **Launch** — `[C]` copy command, `[L]` launch directly, `[S]` save defaults to `~/.config/voice-input/config.toml`

```bash
voice-wizard
```

Navigation: `→`/Enter = next, `←` = back, `↑`/`↓` = select, `Space` = toggle/edit option, `r` = re-check (System Check), `S` = save defaults (Launch), `t` = theme, `q` = quit.

---

## Directory MOTD

`cd`ing into the project directory auto-displays a status banner (binary health, model, mic, quick-ref).

This is wired via a `chpwd` hook in `~/.zshrc` — fires on any `cd` into a directory containing `.motd`.

```bash
cd ~/Documents/claude_creations/voice-input
# → banner displays automatically
```

---

## File Layout

```
voice-input/
├── README.md
├── STATUS.md
├── .motd                          ← directory banner (chpwd hook in ~/.zshrc)
├── voice-ambient/                 ← Rust workspace
│   ├── Cargo.toml
│   ├── .cargo/config.toml         ← CUDA 13.0 build config
│   ├── tests/
│   │   └── cli_integration.rs     ← end-to-end binary CLI validation tests
│   └── src/
│       ├── lib.rs                 ← shared library facade
│       ├── audio.rs               ← PipeWire capture config, downmix, RMS/VAD, beep, quiet_stderr
│       ├── clipboard.rs           ← persistent wl-copy/xclip/xsel + arboard fallback
│       ├── config.rs              ← persistent ~/.config/voice-input/config.toml parser & atomic writer
│       ├── process.rs             ← process-group timeout runner & PATH binary resolution
│       ├── terminal.rs            ← RAII TerminalGuard + POSIX signal shutdown handler
│       ├── text.rs                ← UTF-8 truncation, ANSI/Bidi sanitizer, shell quoting, DB validation
│       ├── theme.rs               ← 5 color themes + atomic persistence
│       ├── whisper_infer/         ← modular Whisper inference engine
│       │   ├── mod.rs             ← context/state loading & transcription (normal + quiet TUI mode)
│       │   ├── model.rs           ← model allowlist, language validation, installed size, VRAM fallback
│       │   ├── gpu.rs             ← CUDA_VISIBLE_DEVICES-aware GPU probing
│       │   └── resample.rs        ← chunked sinc resampler (arbitrary rate → 16 kHz)
│       ├── main.rs                ← voice-ambient TUI entrypoint
│       ├── ambient/               ← ambient TUI modules (app, db, worker, ui/{mod,live,history,overlays})
│       └── bin/
│           ├── audio_test.rs      ← cpal device validation tool
│           ├── voice_input/       ← voice-input CLI (main, record, output, ambient)
│           └── voice_wizard/      ← voice-wizard setup TUI (main, state, checks, command, actions, ui/)
├── tests/                         ← Python & shell regression tests (pytest)
├── sessions/                      ← timestamped session docs
├── diagrams/                      ← architecture diagrams (palette.py + specs/ + gen_diagrams.py)
└── motd/                          ← system motd fragment
```

---

## Hardware Notes

- **UC03 USB headset** native sample rate: **32 kHz mono** — do not force 16 kHz (causes near-silence)
- **PipeWire source:** `alsa_input.usb-UC03_UC03-00.mono-fallback`
- **cpal device name:** `"pipewire"` (PipeWire's ALSA virtual device — routes to WirePlumber default source)
- **Mic gain:** ALSA 127/127 (+23.81 dB) — set during early debug; normalize if clipping observed:
  ```bash
  amixer -c 3 sset Mic 100
  pactl set-source-volume alsa_input.usb-UC03_UC03-00.mono-fallback 100%
  ```
- **WirePlumber default source/sink** persisted at:
  `~/.config/wireplumber/wireplumber.conf.d/51-default-audio.conf`

### Validate audio capture
```bash
cd ~/Documents/claude_creations/voice-input/voice-ambient
./target/release/audio-test
# captures 5 s from "pipewire" device → /tmp/voice-cpal-test.wav
# prints RMS level (should be > 0.01 during speech)
```

---

## Suggested Workflow with Claude Code

Split terminal:
- **Left pane:** Claude Code session
- **Right pane:** `voice-input --mode type --submit`

Speak → press Enter → transcription is typed directly into the Claude Code prompt and submitted.

For transcript logging alongside a long session:
```bash
voice-input --mode ambient --db ~/session-$(date +%Y%m%d).db
```
