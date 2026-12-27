#!/usr/bin/env bash
# Screenshots of the signed-in app for the README (docs/*.png), without touching the saved state.
#   ci/live-shots.sh [output dir]      # default: docs; needs a display and a saved session
# Each shot runs in its own temporary data dir: English UI, a link to the real session, no sound.
# Settings and Liked songs are left out on purpose: they show the account's name, e-mail and library.
# Home shows the account's own recommendations: look at it before committing it.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:-docs}
artist=${SHOT_ARTIST:-8847}
session=$(realpath "${TIDE_DATA_DIR:-.}/tidlers-session.json")
[ -f "$session" ] || { echo "no saved session at $session: sign in with 'make sim' first" >&2; exit 1; }

cargo build -q --release -p tidal-sdl
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Scripted keys start at once, so `up` (a no-op at the top of a page) buys time: about 6 per second.
wait_keys() { printf 'up,%.0s' $(seq "$1"); }

shot() { # name, frames, keys, extra args...
    local name=$1 frames=$2 keys=$3 dir="$tmp/$1"
    shift 3
    mkdir -p "$dir"
    ln -s "$session" "$dir/tidlers-session.json"
    echo '{"locale":"en-US","audio_quality":"max"}' > "$dir/tide-settings.json"
    TIDE_DATA_DIR="$dir" SDL_AUDIODRIVER=dummy timeout 60 target/release/tidal-webos \
        --screenshot="$out/$name.png" --frames="$frames" --keys="$keys" "$@" > "$dir/out.log" 2>&1 \
        || { echo "$name failed:" >&2; tail -5 "$dir/out.log" >&2; return 1; }
    echo "$out/$name.png"
}

pids=()
shot home   700 "" & pids+=($!)
shot artist 800 "" --artist="$artist" & pids+=($!)
shot player 1500 "$(wait_keys 40)ok" --artist="$artist" & pids+=($!)
status=0
for p in "${pids[@]}"; do wait "$p" || status=1; done
exit $status
