#!/usr/bin/env bash
# Builds the Web App: the Dioxus UI for wasm on a pinned nightly with shared
# memory (the Rust AudioWorklet shares memory with the page), then wasm-bindgen
# for the ES module index.html loads. The Server serves the result.
#
# Usage (from anywhere): rs/scripts/build-web.sh [--debug]
# Output: rs/target/web/ (index.html, pkg/)
set -euo pipefail
rs="$(cd "$(dirname "$0")/.." && pwd)"
nightly="$(cat "$rs/nightly-toolchain")"
profile=release; flag=--release
if [ "${1:-}" = "--debug" ]; then profile=debug; flag=; fi
out="$rs/target/web"
# Separate target dir: nightly + atomics artifacts never mix with stable ones.
export CARGO_TARGET_DIR="$rs/target/wasm-threads"
# Atomics alone leave the linker emitting private memory, and then async tasks
# never wake after their first await. These make it shared and imported, so
# wasm-bindgen sets the module up for threads (1 GiB max).
export RUSTFLAGS="-C target-feature=+atomics,+bulk-memory,+mutable-globals \
  -C link-arg=--shared-memory -C link-arg=--import-memory -C link-arg=--max-memory=1073741824 \
  -C link-arg=--export=__wasm_init_tls -C link-arg=--export=__tls_size \
  -C link-arg=--export=__tls_align -C link-arg=--export=__tls_base"

cargo "+$nightly" build $flag --manifest-path "$rs/Cargo.toml" -p akapela-app \
  --no-default-features --features web \
  --target wasm32-unknown-unknown -Z build-std=std,panic_abort

rm -rf "$out"; mkdir -p "$out"
wasm-bindgen --target web --out-dir "$out/pkg" \
  "$CARGO_TARGET_DIR/wasm32-unknown-unknown/$profile/akapela.wasm"
cp "$rs/crates/akapela-app/web/index.html" "$out/index.html"
echo "Built $out"
