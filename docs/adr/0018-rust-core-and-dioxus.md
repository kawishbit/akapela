# One Rust core and one Dioxus UI on every platform

_Supersedes ADRs 0003, 0004, 0009, 0010, and 0015. Amends 0002, 0012, and 0013._

Akapela is a karaoke and recording app, so it should feel like an app: native audio, working with no server, and a phone. It is also built for a self-hoster, so a household Server stays: one library, the heavy Jobs, and the Web App. Today's shape, a Nuxt app that Electron points a window at, gives neither: every platform is a browser, Android isn't possible, and singing against a Server over plain `http://` needs a Chromium flag (ADR 0015).

So Akapela moves to one Rust codebase:

- **One core** (`akapela-core`) holds the domain, the SQLite library, the Jobs, and the API types. It runs inside every App (Standalone) and inside the Server.
- **One DSP crate** (`akapela-dsp`) does pitch and tempo, the Effects, the Stem blend, and the mixing. The live engine and the Mix render run the same code, so what you hear while singing is what the Mix contains. This replaces ADR 0003's two engines that had to sound alike.
- **One audio crate** (`akapela-audio`) records and plays: cpal on Windows, macOS, Linux, and Android, and a Rust AudioWorklet in the Web App. The only hand-written JavaScript in the project is the AudioWorklet registration shim the web platform requires, and it does no processing.
- **One UI** in Dioxus, for the desktop Apps, the Android App, and the Web App. It talks to a `Backend` trait with two implementations: Local (the core in-process, Standalone) and Remote (HTTP to a Server, Connected and the Web App). There are no Dioxus server functions; the Remote backend and the Web App use the same REST API.
- **One Server** binary (axum) serves that API, the Web App with the COOP/COEP headers its AudioWorklet needs, and the Jobs. It is what compose runs.

## What changes, by ADR

- **0003 (live DSP in the browser, final render on the server):** superseded. One Rust implementation of the stretch and Effects runs live and at render. The Effects are judged against today's sound by ear, not sample for sample.
- **0004 (Rubber Band and GPL):** superseded. The stretch is the pure-Rust `timestretch` crate, chosen after a listening test against Rubber Band. Akapela stays GPL-3.0; changing the licence is a separate decision.
- **0009 (Electron wraps the server):** superseded. There is no Electron and no loopback server inside an App. A Standalone App runs the core in-process.
- **0010 (ffmpeg bundled, yt-dlp fetched):** superseded. ffmpeg is gone: decoding is `symphonia`, WAV and FLAC are encoded in Rust, MP3 by LAME compiled in, and the Stem blend and the Mix render are `akapela-dsp`. yt-dlp stays, the only YouTube downloader everywhere, driven through the `yt-dlp` crate with its own downloader turned off. yt-dlp and its JavaScript runtime (Deno on desktop and the Server) are pinned and checksummed. yt-dlp downloads M4A audio, so it never needs ffmpeg. On Android, yt-dlp runs on a Python built for Android and a small JavaScript runtime, both packaged in the APK.
- **0015 (Connected Desktop App):** superseded. Apps record natively, so a Connected App needs no secure context and no Chromium flag, and sings over plain `http://`. The Web App does need one: singing in a browser requires the Server on `https://` or `localhost`, and the self-hosting docs say so.
- **0002 (shared SQLite):** amended. The Rust core takes over today's schema and migration history, so an existing install's library is copied once and carried forward, and the original is left untouched. Backups made today still restore.
- **0012 (Lanes):** amended. The three Lanes carry over unchanged, and Memo exports join the light Lane.
- **0013 (Separation stays on the server):** amended. A Separation runs where the library is: on the device when Standalone (Android included, slowly), on the Server when Connected. Choosing per Job to send work to a Server is left to the sync work that follows this migration.

## How it ships

The Nuxt app, Electron, and the current Docker image keep shipping, with bug fixes only, until the Rust app reaches parity. One major Release (2.0) then replaces all of them. A Release carries a Windows x64 installer, a macOS arm64 DMG, a Linux x64 AppImage, and an Android arm64 APK. The desktop Apps update themselves as they do today; Android is updated by Obtainium from GitHub Releases, so every APK is signed with the same keystore. Compose installs still build from source.

## Considered Options

- **Keep Nuxt and swap only the shell (Tauri, or Dioxus as a thin window).** Rejected: it keeps the browser audio path and its secure-context problem on every platform, and Android would still need a second app.
- **Flutter UI with a Rust core.** Rejected once iOS was dropped: Android is the only mobile target, the Web App is first-class and Flutter's web target is its weakest, and it brings a second language.
- **A different UI framework per platform.** Rejected: every screen would be written more than once.
- **Keep ffmpeg.** Rejected: it can't realistically ship on Android, and with the DSP in Rust it would only be encoding files, which Rust libraries already do.
- **A pure-Rust YouTube downloader (`rusty_ytdl`).** Rejected: YouTube breaks downloaders every few weeks, and yt-dlp is the one that is fixed within days, and can be updated without a Release.
- **Syncing Standalone libraries with a Server in this migration.** Deferred: parity first. The Local/Remote `Backend` split is built so sync can follow.
