# Rust workspace

Akapela on one Rust core and one Dioxus UI (ADR 0018). The plan is GitHub issue #75.
The Nuxt app at the repo root is still what ships until the 2.0 cutover.

| Crate | What it is |
|---|---|
| `akapela-core` | The domain, the library (SQLite and files), the Jobs, and the `Backend` boundary the UI talks to: Local (in-process) and Remote (HTTP to a Server) |
| `akapela-dsp` | Pitch and tempo (`timestretch`), the Effects, and a Take's vocal over the Backing Track: one `Mixer` block that the live engines play and the Mix render writes |
| `akapela-audio` | The live engine: cpal on Windows, macOS, Linux and Android; a Rust AudioWorklet in the browser |
| `akapela-server` | The Server (axum): the API, the Web App and the Jobs. What compose runs |
| `akapela-app` | The one Dioxus UI: desktop Apps, the Android App, and the Web App |

Toolchains: stable is pinned in `rust-toolchain.toml`. The Web App alone builds on the
nightly named in `nightly-toolchain`, for shared memory. `dx` must be the same version as
the `dioxus` crate in `Cargo.lock` (`cargo install dioxus-cli --version <it> --locked`).

## Everyday commands

`scripts/dev.ps1` (PowerShell) and `scripts/dev.sh` (Git Bash, WSL, Linux, macOS) wrap the
commands below; `help` lists them:

```
rs\scripts\dev.ps1 app        # or: rs/scripts/dev.sh app
rs\scripts\dev.ps1 server     # fetches the pinned yt-dlp and Deno the first time
rs\scripts\dev.ps1 web        # builds the Web App, then serves it
rs\scripts\dev.ps1 listen data/tracks/<id>/backing.wav 45
rs\scripts\dev.ps1 check      # fmt, clippy and tests, as CI runs them
```

Settings go in `rs/.env` (copy `rs/.env.example`; it is git-ignored): the Server and the
desktop App read it at startup when run from `rs/`, and a variable set in the shell wins
over it. Under WSL, `dev.sh` builds into `~/.cache/akapela-target` rather than `rs/target`,
so Linux and Windows builds do not share (and double) one folder on the Windows drive.

## The App (desktop)

```
cd rs
cargo run -p akapela-app
```

The library lives in `library/` under the platform's data directory (`%APPDATA%\Akapela`,
`~/.local/share/Akapela`, `~/Library/Application Support/Akapela`; the app's files
directory on Android). On first launch, if the Desktop App's library or `./data` is there,
the App offers to bring it over: it copies it and never writes to the original.
`AKAPELA_DATA_DIR` points the library somewhere else, for example a scratch library while
developing:

```
AKAPELA_DATA_DIR=target/dev-library cargo run -p akapela-app
```

`AKAPELA_SERVER=http://host:3000` makes the App Connected instead: it talks to that
Server rather than a library of its own.

**macOS (M1):** run from Terminal. The first recording asks for microphone access for
Terminal; allow it, then quit and run again.

## The Server and the Web App

One-time setup for the Web App:

```
rustup toolchain install "$(cat rs/nightly-toolchain)" --component rust-src --target wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <the wasm-bindgen version in Cargo.lock> --locked
```

Build the Web App, then run the Server, which serves it:

```
rs/scripts/build-web.sh
cd rs
cargo run -p akapela-server -- --web target/web
```

The Server reads `AKAPELA_DATA_DIR` (or the Nuxt-era `NUXT_DATA_DIR`) for its library,
`./data` by default, and listens on `HOST`:`PORT`, `0.0.0.0:3000` by default. Before it
upgrades an older library it copies the database into `backups/` there, and says where.

Lyrics come from LRCLIB, which needs no account. Set `AKAPELA_GENIUS_TOKEN` to a Genius API
token to offer Genius as well; the App reads it too, for its own library.

Importing from YouTube runs yt-dlp, with Deno as the JavaScript runtime YouTube now needs. The
Server finds both on `PATH`, or where `AKAPELA_YTDLP` and `AKAPELA_JS_RUNTIME` point. The
versions Akapela is tested with are pinned, with their SHA-256, in `binaries.json`;
`cargo run -p akapela-server --bin fetch-binaries -- <dir> [platform]` downloads and checks them
(a mismatch fails). The desktop App needs none of this: it fetches the pinned pair into its
library's `cache/bin` the first time a link is imported, and Settings can update yt-dlp there.

Open `http://localhost:3000`. Singing needs `localhost` or `https://`: a browser only grants
the microphone to a secure context. The page must be cross-origin isolated
(`crossOriginIsolated` is `true`), which the Server's COOP/COEP headers do.

Why the web build is unusual: playback runs the Rust stretch inside an AudioWorklet, which
shares memory with the page. That needs nightly (`-Z build-std` with atomics), the linker
flags in `scripts/build-web.sh` that make the memory shared, and the two cross-origin
headers. Without the linker flags the page renders but never updates: async tasks never
wake after their first `await`. The only hand-written JavaScript is
`crates/akapela-audio/src/web/capture-worklet.js`, which registers the microphone worklet
and forwards samples to Rust, and the one-line loader in `crates/akapela-app/web/index.html`.

## Android

Needs the Android SDK with an NDK (r29 tested), and `ANDROID_HOME`, `ANDROID_NDK_HOME` and
`JAVA_HOME` (Android Studio's `jbr`) set.

```
cd rs
dx build --platform android --target x86_64-linux-android -p akapela-app    # emulator
dx build --platform android --target aarch64-linux-android -p akapela-app   # phone
```

`crates/akapela-app/Dioxus.toml` declares the microphone, which dx writes into the manifest
as `RECORD_AUDIO`; the App still asks for it at runtime (`akapela-audio/src/android.rs`).

## Checks

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI (`.github/workflows/rust.yml`) runs these on Windows, macOS arm64 and Linux, plus a
`cargo check` for `aarch64-linux-android` and for the wasm target. For Android targets
locally, point `CC_aarch64_linux_android` at the NDK's `aarch64-linux-android24-clang`
(dx does this itself), since SQLite is compiled in.

## Listening test (stretch quality)

```
rs/scripts/listening-test.sh data/tracks/<id>/backing.wav 45
```

Writes `rs/target/listening/`: a clip, then `rust_*` and `rubberband_*` pairs at 0 st,
+3 st, −3 st, 0.8× and 1.2×, to compare by ear. It needs the Nuxt app's `node_modules`
for the Rubber Band side, so it goes with the Nuxt app at cutover.
