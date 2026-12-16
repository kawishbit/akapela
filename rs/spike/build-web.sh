#!/usr/bin/env bash
# Builds the browser spike: nightly Rust with wasm atomics (shared memory for
# the AudioWorklet), then wasm-bindgen for the ES module the page loads.
#
# Usage (from anywhere): rs/spike/build-web.sh
# Then: cargo run --release -p akapela-spike-server -- target/web-spike <backing.wav>
set -euo pipefail
rs="$(cd "$(dirname "$0")/.." && pwd)"
out="$rs/target/web-spike"
# Separate target dir: nightly + atomics artifacts never mix with stable ones.
export CARGO_TARGET_DIR="$rs/target/wasm-threads"
# Atomics alone leave the linker emitting private memory; these make it shared
# and imported, so wasm-bindgen sets the module up for threads (1 GiB max).
export RUSTFLAGS="-C target-feature=+atomics,+bulk-memory,+mutable-globals \
  -C link-arg=--shared-memory -C link-arg=--import-memory -C link-arg=--max-memory=1073741824 \
  -C link-arg=--export=__wasm_init_tls -C link-arg=--export=__tls_size \
  -C link-arg=--export=__tls_align -C link-arg=--export=__tls_base"

cargo +nightly build --release --manifest-path "$rs/Cargo.toml" -p akapela-web-spike \
  --target wasm32-unknown-unknown -Z build-std=std,panic_abort

mkdir -p "$out"
wasm-bindgen --target web --out-dir "$out/pkg" \
  "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/akapela-web-spike.wasm"
cp "$rs/spike/web/index.html" "$out/index.html"
echo "Built $out"
