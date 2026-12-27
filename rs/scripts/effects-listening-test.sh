#!/usr/bin/env bash
# Listening test for the Effects: the Rust reverb and low-pass (akapela-dsp)
# against the Nuxt app's ffmpeg filter graph (server/lib/audio.ts,
# appendEffects), same clip, same settings, same impulse response. Writes
# pairs to rs/target/listening-effects/ to A/B by ear.
#
# Usage (from the repo root): rs/scripts/effects-listening-test.sh <backing.wav> [seconds]
set -euo pipefail
input="$1"; seconds="${2:-30}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/rs/target/listening-effects"
ir="$root/rs/crates/akapela-dsp/assets/large-hall-ir.wav"

cargo run --quiet --release --manifest-path "$root/rs/Cargo.toml" -p akapela-dsp \
  --example effects_compare -- "$input" "$out" "$seconds"

# Same cases as CASES in effects_compare.rs: reverb amount, low-pass Hz.
for c in "30 20000" "70 20000" "0 2000" "0 8000" "40 4000"; do
  set -- $c
  graph="[0:a]anull[a0]"; label=a0
  if [ "$1" -gt 0 ]; then
    wet=$(awk "BEGIN{printf \"%.6f\", $1/100}"); dry=$(awk "BEGIN{printf \"%.6f\", 1-$1/100}")
    graph="$graph;[a0]asplit=2[dry][wet_in];[wet_in][1:a]afir=dry=1:wet=1[wet];[dry][wet]amix=inputs=2:weights=$dry $wet:normalize=0[rev]"
    label=rev
  fi
  if [ "$2" -lt 20000 ]; then
    graph="$graph;[$label]lowpass=f=$2[lp]"; label=lp
  fi
  name="ffmpeg_r$1_lp$2.wav"
  ffmpeg -loglevel error -y -i "$out/clip.wav" -i "$ir" -filter_complex "$graph" -map "[$label]" "$out/$name"
  echo "$name"
done
echo "Pairs are in $out"
