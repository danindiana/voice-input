#!/usr/bin/env bash
# voice-input.sh — legacy Bash/Python push-to-talk wrapper (superseded by Rust voice-input)
#
# Usage:
#   ./voice-input.sh                    # record, show animated transcript, exit clean (default)
#   ./voice-input.sh --clip             # copy transcript to clipboard
#   ./voice-input.sh --type             # type transcript into active window (xdotool)
#   ./voice-input.sh --type --submit    # type + press Return
#   ./voice-input.sh --print            # print to stdout only (for scripting)
#   ./voice-input.sh --ambient          # continuous ambient mode (Ratatui TUI, auto-saves txt)
#   ./voice-input.sh --ambient --no-save               # ambient, no file saved
#   ./voice-input.sh --ambient --db /path/to/db.sqlite # ambient + SQLite logging
#
# Max recording window (push-to-talk modes): 65 seconds (press Enter to stop early)
# Audio feedback: low beep = recording started, high beep = stopped
#
# Requires: parec, sox, faster-whisper (venv), xdotool, xclip
# Ambient also requires: voice-ambient binary (cd voice-ambient && cargo build --release)

set -euo pipefail

# libcublas.so.12 lives with Ollama's bundled CUDA libs
export LD_LIBRARY_PATH="/usr/lib/ollama${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

VENV="${VOICE_VENV:-/home/jeb/programs/python_programs/venv}"
SCRIPT_DIR="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
TRANSCRIBE="$SCRIPT_DIR/transcribe.py"
MIC_SOURCE="${VOICE_MIC_SOURCE:-alsa_input.usb-UC03_UC03-00.mono-fallback}"
AUDIO_SINK="${VOICE_AUDIO_SINK:-alsa_output.usb-UC03_UC03-00.analog-stereo}"
MAX_SECONDS=65
DB_PATH=""
TMPRAW=""
TMPWAV=""
TMPOUT=""
PAREC_PID=""

usage() {
    cat <<'EOF'
voice-input — push-to-talk speech-to-text (legacy bash wrapper)

USAGE
  voice-input.sh [OPTIONS]

OUTPUT MODES (mutually exclusive; default: clean exit)
  (none)        Show animated (or plain with --no-fancy) transcript, then exit.
  --clip        Copy transcribed text to the clipboard (xclip).
  --print       Print two lines to stdout (after any animation):
                  Line 1: each word with its superscript timestamp  (hello¹·²ˢ world²·⁴ˢ)
                  Line 2: plain text only                           (hello world)
  --type        Type transcribed text into the active window via xdotool.
  --submit      Used with --type. Sends the Return key after typing.
  --ambient     Continuous push-to-listen mode (execs Rust voice-ambient TUI).
  --db <path>   Used with --ambient. Write utterances to a SQLite database.
  --no-save     Used with --ambient. Disable plain-text transcript auto-save.
  --model <m>   Override the whisper model (default: large-v3).

DISPLAY OPTIONS
  --fancy       Animate each word as it is transcribed (default).
  --no-fancy    Skip animation; faster for scripting.

OTHER
  --help, -h    Show this help and exit.
EOF
}

die() {
    echo "[voice-input] Error: $*" >&2
    exit 1
}

MODE="default"  # default | print | clip | type | ambient
FANCY=true
SUBMIT=false
NO_SAVE=false
MODEL=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --help|-h)
            usage
            exit 0
            ;;
        --clip)     MODE="clip"    ;;
        --print)    MODE="print"   ;;
        --type)     MODE="type"    ;;
        --ambient)  MODE="ambient" ;;
        --submit)   SUBMIT=true    ;;
        --no-save)  NO_SAVE=true   ;;
        --fancy)    FANCY=true     ;;
        --no-fancy) FANCY=false    ;;
        --db)
            [[ $# -ge 2 && -n "$2" ]] || die "--db requires a non-empty path argument"
            DB_PATH="$2"
            shift
            ;;
        --db=*)
            DB_PATH="${1#--db=}"
            [[ -n "$DB_PATH" ]] || die "--db requires a non-empty path"
            ;;
        --model)
            [[ $# -ge 2 && -n "$2" ]] || die "--model requires a non-empty model name"
            MODEL="$2"
            shift
            ;;
        --model=*)
            MODEL="${1#--model=}"
            [[ -n "$MODEL" ]] || die "--model requires a non-empty model name"
            ;;
        *)
            die "unknown option: $1 (try --help)"
            ;;
    esac
    shift
done

if [[ -n "$MODEL" ]]; then
    if [[ ! "$MODEL" =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$ || "$MODEL" == *".."* ]]; then
        die "invalid model name: $MODEL"
    fi
    export VOICE_WHISPER_MODEL="$MODEL"
fi

# Ambient mode: hand off entirely to the Rust TUI binary (no push-to-talk recording)
if [[ "$MODE" == "ambient" ]]; then
    BINARY="$SCRIPT_DIR/voice-ambient/target/release/voice-ambient"
    if [[ ! -x "$BINARY" ]]; then
        echo "[voice-input] ambient binary not found. Build it first:" >&2
        echo "  cd $SCRIPT_DIR/voice-ambient && cargo build --release" >&2
        exit 1
    fi
    ARGS=()
    if [[ -n "$MODEL" ]]; then
        ARGS+=("--model=$MODEL")
    fi
    if [[ -n "$DB_PATH" ]]; then
        ARGS+=("--db=$DB_PATH")
    fi
    if [[ "$NO_SAVE" == true ]]; then
        ARGS+=(--no-save)
    fi
    exec "$BINARY" "${ARGS[@]}"
fi

# Idempotent cleanup on EXIT; INT/TERM exit immediately with proper signal codes
# instead of deleting temp files and resuming execution.
cleanup() {
    if [[ -n "$PAREC_PID" ]]; then
        kill "$PAREC_PID" 2>/dev/null || true
        wait "$PAREC_PID" 2>/dev/null || true
        PAREC_PID=""
    fi
    if [[ -n "$TMPRAW" || -n "$TMPWAV" || -n "$TMPOUT" ]]; then
        rm -f -- "$TMPRAW" "$TMPWAV" "$TMPOUT"
        TMPRAW=""
        TMPWAV=""
        TMPOUT=""
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

umask 077
TMPRAW=$(mktemp /tmp/voice-XXXXXX.raw)
TMPWAV=$(mktemp /tmp/voice-XXXXXX.wav)
TMPOUT=$(mktemp /tmp/voice-XXXXXX.txt)

# Play a tone through the headset: beep <freq> <duration_sec>
beep() {
    local freq="${1:-440}" dur="${2:-0.12}"
    if command -v sox >/dev/null 2>&1 && command -v paplay >/dev/null 2>&1; then
        sox -n -t wav - synth "$dur" sine "$freq" 2>/dev/null \
            | paplay --device="$AUDIO_SINK" 2>/dev/null &
    fi
}

# --- Record ---
echo "[voice-input] Recording (max ${MAX_SECONDS}s)... press Enter to stop early." >&2
beep 480 0.15   # low tone = start

# Write raw PCM to file — avoids WAV header race when stopped.
parec --device="$MIC_SOURCE" --format=s16le --rate=32000 --channels=1 \
      --raw > "$TMPRAW" &
PAREC_PID=$!

# Verify parec did not immediately fail (e.g., missing PipeWire source).
sleep 0.05
if ! kill -0 "$PAREC_PID" 2>/dev/null; then
    wait "$PAREC_PID" 2>/dev/null || true
    PAREC_PID=""
    die "parec failed to start recording from '$MIC_SOURCE'"
fi

# Block until Enter or MAX_SECONDS timeout (native bash timeout — no orphan sleep subshell).
if [[ -r /dev/tty ]]; then
    read -t "$MAX_SECONDS" -r _ < /dev/tty || true
else
    sleep "$MAX_SECONDS"
fi

kill "$PAREC_PID" 2>/dev/null || true
wait "$PAREC_PID" 2>/dev/null || true
PAREC_PID=""

beep 880 0.15   # high tone = stopped

if [[ ! -s "$TMPRAW" ]]; then
    echo "[voice-input] No audio captured." >&2
    exit 0
fi

# Convert raw PCM → WAV now that recording is cleanly done
sox -t raw -r 32000 -e signed -b 16 -c 1 "$TMPRAW" "$TMPWAV"

echo "[voice-input] Transcribing..." >&2

# --- Transcribe (single Whisper pass even with --fancy + --print/--clip/--type) ---
TEXT=""
if [[ "$FANCY" == true ]]; then
    case "$MODE" in
        default)
            "$VENV/bin/python3" "$TRANSCRIBE" "$TMPWAV" --fancy
            exit 0
            ;;
        print)
            "$VENV/bin/python3" "$TRANSCRIBE" "$TMPWAV" --fancy --write-dual "$TMPOUT"
            cat -- "$TMPOUT"
            exit 0
            ;;
        clip|type)
            "$VENV/bin/python3" "$TRANSCRIBE" "$TMPWAV" --fancy --write-plain "$TMPOUT"
            TEXT="$(cat -- "$TMPOUT")"
            ;;
    esac
else
    case "$MODE" in
        default)
            "$VENV/bin/python3" "$TRANSCRIBE" "$TMPWAV"
            exit 0
            ;;
        print)
            "$VENV/bin/python3" "$TRANSCRIBE" "$TMPWAV" --dual
            exit 0
            ;;
        clip|type)
            TEXT="$("$VENV/bin/python3" "$TRANSCRIBE" "$TMPWAV")"
            ;;
    esac
fi

if [[ -z "${TEXT:-}" ]]; then
    echo "[voice-input] No speech detected." >&2
    exit 0
fi

# --- Output ---
case "$MODE" in
    type)
        # Strip newlines/tabs/control chars so --type without --submit cannot press Enter.
        CLEAN_TEXT="$(printf '%s' "$TEXT" | tr '\r\n\t' '   ' | tr -d '[:cntrl:]')"
        if [[ -z "$CLEAN_TEXT" ]]; then
            echo "[voice-input] No speech detected." >&2
            exit 0
        fi
        sleep 0.1
        xdotool type --clearmodifiers --delay 20 -- "$CLEAN_TEXT"
        if [[ "$SUBMIT" == true ]]; then
            xdotool key Return
        fi
        ;;
    clip)
        # Detach stdout/stderr so xclip's forked selection daemon never hangs callers.
        printf '%s' "$TEXT" | xclip -selection clipboard >/dev/null 2>&1
        echo "[voice-input] Copied to clipboard." >&2
        ;;
esac
