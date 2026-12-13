<p align="center">
  <img src="./assets/readme/hero.svg" width="100%" alt="Akapela — self-hosted karaoke: import a song, sing along to synced Lyrics, and mix down your Take">
</p>

<p align="center">
  <a href="https://github.com/kawishbit/akapela/releases/latest"><img src="https://img.shields.io/github/v/release/kawishbit/akapela?label=release" alt="Latest release"></a>
  <a href="https://github.com/kawishbit/akapela/releases"><img src="https://img.shields.io/github/downloads/kawishbit/akapela/total" alt="Downloads"></a>
  <a href="https://github.com/kawishbit/akapela/actions/workflows/desktop-release.yml"><img src="https://img.shields.io/github/actions/workflow/status/kawishbit/akapela/desktop-release.yml?label=desktop%20build" alt="Desktop build"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-informational" alt="Platforms: Windows, macOS, Linux">
  <a href="./LICENSE"><img src="https://img.shields.io/github/license/kawishbit/akapela" alt="License: GPL-3.0"></a>
  <a href="https://akapela.kawishbit.com"><img src="https://img.shields.io/badge/website-akapela.kawishbit.com-blue" alt="Website"></a>
</p>

Self-hosted karaoke. Import a song from YouTube or a file, remove the vocals, sing along to synced lyrics with the pitch and tempo you like, and keep the recording.

Everything stays on your machine. The only outside services Akapela talks to are the lyrics providers you choose to use.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="./assets/readme/demo-light.gif">
    <img src="./assets/readme/demo.gif" width="100%" alt="Akapela demo: Tonight's queue, searching the Library, slowing the Tempo and bringing in a little Guide Vocal on a Track's Mixing desk, then singing as the Lyrics follow the Backing Track">
  </picture>
</p>

Special thanks to [Ultimate Vocal Remover](https://github.com/Anjok07/ultimatevocalremovergui), [MDX-Net](https://github.com/kuielab/mdx-net), [python-audio-separator](https://github.com/nomadkaraoke/python-audio-separator), [yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org), [Rubber Band](https://breakfastquay.com/rubberband/), [LRCLIB](https://lrclib.net), [Nuxt](https://nuxt.com), [Electron](https://www.electronjs.org), and [Aspire](https://aspire.dev).

## What it does

- **Import** from a YouTube link or an `mp3`, `m4a`, `wav`, `flac`, or `ogg` file.
- **Remove the vocals** to get an instrumental.
- **Get lyrics** from LRCLIB or Genius, or paste your own. Synced lyrics scroll as you sing.
- **Change pitch and tempo**, and add reverb.
- **Sing and record**, then line your voice up, set the levels, and download the result as MP3 or WAV.

## Get it

### Desktop app

**[Download Akapela](https://github.com/kawishbit/akapela/releases/latest)** for Windows, macOS (Apple Silicon), or Linux (AppImage). Open it and sing; nothing else to install.

The installers aren't signed yet, so the first launch needs one extra click:

- **Windows:** on "Windows protected your PC", choose **More info → Run anyway**.
- **macOS:** choose **Done**, then **System Settings → Privacy & Security → Open Anyway**.

### On a server, with Docker

To reach it from every device in the house, you need Docker with Compose and Git:

```
git clone https://github.com/kawishbit/akapela.git
cd akapela
docker compose up -d
```

Then open <http://localhost:3000>.

> **There is no login.** Anyone who can reach the port can see and use your library. Keep it on your own network, or put it behind a VPN or a reverse proxy with authentication.

### On a phone or tablet

There's no app to download from a store. Akapela installs from the browser instead, from your Docker server's address:

- **iPhone and iPad:** open it in Safari, tap **Share**, then **Add to Home Screen**.
- **Android:** open it in Chrome, open the **⋮** menu, then tap **Install app** (or **Add to Home screen**).

It then opens from its own icon, full screen, like any other app. Browsing, importing and the Queue work straight away. **To sing and record, the address has to start with `https://`**: phones only give a page the microphone over a secure connection. [Singing from another device](docs/self-hosting.md#singing-from-another-device) shows the ways to get one.

For the port, the data folder, the Genius token, updating, and backups, see [Self-hosting](docs/self-hosting.md). If something breaks, see [Troubleshooting](docs/troubleshooting.md).

## Roadmap

Roughly in order. Details in [ROADMAP.md](ROADMAP.md).

- [x] Backup and restore
- [x] Desktop app
- [x] Shorter README
- [x] Jobs page: see and manage everything that's processing
- [x] Queue: line up songs to sing
- [x] Connect the desktop app to your own server
- [x] Vocal removal: choice of model, GPU support, smaller files
- [x] Guide Vocal: keep a little of the original singer to sing along to
- [x] Spotify playlist import
- [x] YouTube playlist import
- [ ] More languages
- [ ] Automatic lyrics timing
- [ ] Lyrics syncing for unsynced lyrics
- [ ] Memos: record yourself without a backing track, with EQ, filter and pitch
- [ ] A new layout for Settings
- [ ] More vocal removal options: karaoke models that keep the backing vocals, quality presets, ensembles
- [ ] Deezer and SoundCloud import
- [ ] Automatic latency calibration
- [ ] YouTube video playback alongside the song

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

GPL-3.0-only. See [LICENSE](LICENSE).
