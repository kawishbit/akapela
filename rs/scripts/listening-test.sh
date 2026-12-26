#!/usr/bin/env bash
# Listening test: the Rust stretch (timestretch) against today's Rubber Band,
# same clip, same settings. Writes pairs to rs/target/listening/ to A/B by ear.
#
# Usage (from the repo root): rs/scripts/listening-test.sh <backing.wav> [seconds]
set -euo pipefail
input="$1"; seconds="${2:-45}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/rs/target/listening"

cargo run --quiet --release --manifest-path "$root/rs/Cargo.toml" -p akapela-dsp \
  --example stretch_compare -- "$input" "$out" "$seconds"

wasm="$root/node_modules/rubberband-wasm/dist/rubberband.wasm"
# Same cases as CASES in stretch_compare.rs: semitones, tempo.
for c in "0 1.0" "3 1.0" "-3 1.0" "0 0.8" "0 1.2"; do
  set -- $c
  ratio=$(node -e "console.log(1/$2)")
  scale=$(node -e "console.log(Math.pow(2,$1/12))")
  name=$(printf "rubberband_p%+g_t%s.wav" "$1" "$2")
  node "$root/server/lib/stretch/stretch-cli.ts" "$wasm" "$out/clip.wav" "$out/$name" "$ratio" "$scale"
  echo "$name"
done
echo "Pairs are in $out"
