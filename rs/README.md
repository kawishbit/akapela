# Rust workspace

The native app on the Rust core + Dioxus direction. The Nuxt app at the repo root is
still what ships; nothing here replaces it yet.

| Crate | What it is |
|---|---|
| `akapela-core` | The Library on this device: Tracks and Takes in SQLite, their audio as files, and the `Backend` boundary the UI talks to |
| `akapela-app` | The app: Library and Sing screens in Dioxus (desktop on Windows, Linux and macOS; mobile on Android) |
| `akapela-audio` | The live engine: plays the stretched Backing Track and records a Take (cpal) |
| `akapela-dsp` | Pitch and tempo (`timestretch`), WAV I/O |
| `akapela-spike*` | The throwaway spike; see `spike/README.md` |

## Running it

```
cd rs
cargo run -p akapela-app
```

Import an audio file (WAV, FLAC, MP3, M4A or Ogg Vorbis), open the Track, Play, change
pitch and tempo, Record, sing, Stop. Each Take is stored with the Track.

The Library lives in the platform's data directory (`%APPDATA%\Akapela`,
`~/.local/share/Akapela`, `~/Library/Application Support/Akapela`; the app's files
directory on Android). Set `AKAPELA_DATA_DIR` to use another one, for example a scratch
Library while developing:

```
AKAPELA_DATA_DIR=target/dev-library cargo run -p akapela-app
cargo run --release -p akapela-core --example import -- target/dev-library some-song.mp3
```

## Android

Same setup as the spike (`spike/README.md`): SDK, NDK, `ANDROID_HOME`,
`ANDROID_NDK_HOME`, `JAVA_HOME`. Then:

```
dx build --platform android --target aarch64-linux-android -p akapela-app
```

Importing on Android is not there yet (it needs the system file picker), so the
Library starts empty there.

## Checks

```
cargo test -p akapela-core
cargo clippy -p akapela-core -p akapela-app --all-targets -- -D warnings
```

For Android targets, `cargo clippy --target aarch64-linux-android` also compiles
SQLite, so point `CC_aarch64_linux_android` at the NDK's
`aarch64-linux-android24-clang` (dx does this itself).
