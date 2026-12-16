# Rust spike

Throwaway checks for the Rust core + Dioxus direction. Nothing here ships.

| Crate | What it proves |
|---|---|
| `akapela-dsp` | Pure-Rust pitch/tempo (`timestretch`) for live preview and offline render: one implementation |
| `akapela-audio` | Native engine on cpal: plays the stretched Backing Track and records a Take, no webview audio |
| `akapela-spike` | Dioxus desktop UI over the engine: load, play, live pitch/tempo, record, save |
| `akapela-web-spike` | The same loop in the browser: Dioxus web, the stretch running in a Rust AudioWorklet |
| `akapela-spike-server` | Serves the web spike with the COOP/COEP headers it needs, and accepts Take uploads |

## Listening test (stretch quality)

```
rs/spike/listening-test.sh data/tracks/<id>/backing.wav 45
```

Writes `rs/target/listening/`: `clip.wav`, then `rust_*` and `rubberband_*` pairs at
0 st, +3 st, −3 st, 0.8× and 1.2×. Compare each pair by ear, on headphones.

## Engine probe (no UI)

```
cd rs
cargo run --release -p akapela-audio --example probe -- ../data/tracks/<id>/backing.wav target/probe-take.wav 8
```

Plays 8 s, switches to +3 st / 1.1× halfway, records the mic throughout, and prints
position, mic peak and underruns. Expect `underruns 0`.

## The app

```
cd rs
cargo run --release -p akapela-spike -- ../data/tracks/<id>/backing.wav
```

Load, Play, move the sliders while it plays, Record Take, sing, Stop recording.
The Take is written to the temp directory and the path is shown.

**macOS (M1):** run from Terminal. The first Record asks for microphone access
for Terminal. Allow it, then quit and run again.

## Android

Needs the Android SDK with an NDK (r29 tested), and `ANDROID_HOME`, `ANDROID_NDK_HOME`
and `JAVA_HOME` (Android Studio's `jbr`) set.

```
cd rs
dx build --platform android --target x86_64-linux-android -p akapela-spike    # emulator
dx build --platform android --target aarch64-linux-android -p akapela-spike   # phone
```

The APK is `target/dx/akapela-spike/debug/android/app/app/build/outputs/apk/debug/app-debug.apk`.
`crates/akapela-spike/Dioxus.toml` declares the microphone, which dx writes into the
manifest as `RECORD_AUDIO`; the app still asks for it at first launch. There is no file
to load on a device, so use "Use test backing". The Take is saved in the app's files
directory (`/data/user/0/dev.akapela.spike/files`), not the temp directory.

## The browser

One-time setup:

```
rustup toolchain install nightly --component rust-src --target wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked   # must match Cargo.lock
```

Build and serve:

```
rs/spike/build-web.sh
cd rs
cargo run --release -p akapela-spike-server -- target/web-spike ../data/tracks/<id>/backing.wav
```

Open `http://localhost:8080` in Chrome or Firefox. It must be `localhost` (or `https://`):
browsers only grant the microphone to a secure context. The page should say
`crossOriginIsolated: true`. Play, move the sliders, Open microphone (allow it), Record Take,
sing, Stop recording. The Take is uploaded and saved as `akapela-web-take.wav` in the temp
directory; the page shows the path.

Why the build is unusual: playback runs the Rust stretch inside an AudioWorklet, which
shares memory with the page. That needs nightly (`-Z build-std` with atomics), linker
flags that make the memory shared, and the two cross-origin headers the server sends.
Without the linker flags the page renders but never updates: async tasks never wake.

The only hand-written JS is `crates/akapela-audio/src/web/capture-worklet.js`, which
registers the microphone worklet and forwards samples to Rust.
