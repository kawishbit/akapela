# Roadmap

What's planned, in roughly the order it'll be tackled, and what's still being explored. Nothing here has a date. The README carries the one-line version of this list; this file carries the reasoning.

Capitalised terms (Track, Job, Separation, Queue, ...) are defined in `CONTEXT.md`.

## Done

- **Backup and restore** from Settings.
- **Desktop App** (Electron), ADR 0009.
- **Shorter README.** The README says what Akapela is, how to get it, and nothing else. Self-hosting detail lives in `docs/self-hosting.md`, fixes in `docs/troubleshooting.md`, development in `CONTRIBUTING.md`. ADRs aren't linked from the README: they're for people changing the code, not people running it.
- **Jobs page.** `/jobs` lists every Job (imports, Separations, Mixes) with its Track, what it's doing, its state, and its progress; a Separation reports a real percentage, chunk by chunk. Cancel a queued or running Job, retry a failed one, clear finished ones. Cancelling puts the target back the way it was: a Separation's Track returns to no Stems or to the Stems it had, a cancelled import's Track is deleted, a cancelled Mix's row is deleted. Jobs run in two Lanes, heavy for Separations and light for everything else, so a Mix never waits behind a Separation (ADR 0012). A header badge counts what's queued or running, and a Library card's progress chip opens its Job's row. Spec in `.scratch/jobs-page/`.
- **Queue.** One Queue per install, on the server, shared by every device. `/queue` adds (with an optional singer name), removes, drags to reorder, **Play next**, renames, clears, and searches the Library to add from. Singing an entry uses it up when the turn ends, and **Up next** offers whoever is first; nothing starts on its own. An entry whose Separation hasn't finished asks first: sing over the original, or leave it for now. Spec in `.scratch/queue/`.
- **Connect the Desktop App to your server.** First launch asks **Use this computer** or **Connect to a server**; **Change server** in Settings asks again. Connected, the app starts nothing of its own, never falls back to a local library, refuses a server newer than itself, and waits and reconnects when the server goes away. It grants exactly the entered origin secure-context status, so a laptop can sing from a compose install over plain `http://` (ADR 0015). `docs/self-hosting.md` says why singing needs that. One check is still open: recording a Take Connected to a real second machine, which the suite can't do. Spec in `.scratch/connected-desktop/`.
- **Separation: models, acceleration, storage.** A four-minute song separates in about 70 s on the CPU, down from about 200 s, and in about 10 s on a GPU. Settings picks the default Separation Model from a checked MDX-Net catalog (`Inst_Main`, `Inst_HQ_3`, `Inst_HQ_4`, `Kim_Vocal_2`) and says which are downloaded; each downloads the first time it's used, and a Track can be separated again with another. A Separation uses all cores but one by default, at lowered OS priority. Hardware acceleration is on when a GPU backend is found: DirectML on Windows, CoreML on Apple Silicon, CUDA in Docker through the opt-in `gpu` target. A GPU that fails partway through finishes on the CPU. The Backing Track master and Stems can be stored as WAV, FLAC, or MP3 320 (ADR 0016). Every change was held to the Stems' sample correlation ≥ 0.999 against the previous output. One question is still open: the STFT's sign convention, which needs a comparison against UVR on real music (ticket 09). Spec in `.scratch/faster-separation/`.
- **Spotify playlist import.** Paste a Spotify playlist or album link and Akapela lists its songs as a checklist, with how many it will import and roughly how long their Separations will take on this install. Every song is ticked except one whose Song is already in the Library or earlier in the same list. Each ticked song becomes a Track with its Song confirmed from Spotify's artist and title. Its import Job finds it on YouTube, taking the first result within ±10 s of Spotify's duration and preferring "Topic" uploads, then anything that isn't a music video. It then downloads the song, fetches its Lyrics, and queues its Separation, all without asking. A song with no match fails, and is retried with a pasted YouTube link. The rest of the decisions:
  - **Reading Spotify.** The playlist is read from Spotify's public embed page, with no login. This is route (a); routes (b) and (c) are under Later. It sits behind `PlaylistReader`, the way `SourceFetcher` wraps yt-dlp, because the page is unofficial and can change without warning.
  - **At most 100 songs.** The embed page lists at most 100 songs, and the September 2026 spike found no cheap way past that. So a playlist or album over 100 is refused whole, and the singer is asked to make a shorter copy. This replaces the earlier "no cap" decision. The checklist still shows the cost of what's ticked.
  - **One Track per Song.** No two Tracks share a Song, anywhere in the app. Two Songs are the same when their artist and title match exactly, so a remaster is another Song.
  - **The playlist Lane.** Playlist Imports run their imports on a third Lane, so a Mix never waits behind a hundred downloads (ADR 0012 amendment).
  - **The Jobs page.** Each Playlist Import is one row there, with its progress and **Cancel all**.

  Spec in `.scratch/spotify-import/`.

- **YouTube playlist import.** A YouTube or YouTube Music playlist link (or an album) opens the same checklist as Spotify, listed by yt-dlp, with the same cap of 100. Private and deleted videos are left out and counted. Each ticked video becomes a Track with its own link, so there is no search. A video already in the Library, by its link, can't be ticked. A Track gets a Song only when YouTube names its artist and track, as YouTube Music and "Topic" uploads do, and Lyrics are fetched only for those. A video opened inside a playlist still imports alone, with an offer to import the whole playlist. Mixes and channels are refused. Every checklist, Spotify's too, now has a switch to separate each song after it's imported, on by default, for a playlist of karaoke videos that need none. Issue #41.

- **Stem Levels.** A separated Track's Backing Source is Original or Stems, and Stems blend the Guide Vocal (the original singer) and the Instrumental, each from silent to as separated. Sliders on the Track page, the Sing screen, and Review change them live. A Take records them as they were when recording started, and a Mix can use others, so you can sing with a faint guide and render without it. Both engines blend before their one stretch (ADR 0003 amendment). Spec in `.scratch/stem-levels/`.

## 1. More languages

**Decided** (ADR 0014)

- `@nuxtjs/i18n`, with one JSON file per language, loaded only when that language is used. Adding a language means adding one JSON file.
- The browser's language is the default; Settings can override it.
- Server errors the singer sees (a failed Job's reason, for example) are sent as stable codes, and the browser translates them. Logs stay in English.
- Worth doing early: every new screen adds more text to move into the JSON files.
- Indonesian comes after English, and ships complete and reviewed rather than falling back to English half-way.
- The Language is chosen per device (a cookie), not per install, and URLs carry no language prefix (ADR 0014 amendment).
- Only the Nuxt app is translated this round. The Desktop shell's own menus, dialogs, and first-launch chooser, and the Website, stay English (see Later).

Spec and tickets in `.scratch/localisation/`.

## 2. Automatic lyrics timing (Auto Lyrics Offset)

Synced Lyrics from LRCLIB are timed against the studio recording. A YouTube upload with a longer intro drifts by a constant amount, which the singer fixes today by hand with the Lyrics Offset.

**Decided**

- Detect the offset automatically, by comparing where singing starts in the Vocals Stem with where the Synced Lyrics say the first lines are. This needs no speech model.
- When the Track has no Lyrics Offset yet (the normal case after import), the detected one is applied and shown as "Offset set automatically: +1.2 s", with Undo.
- An offset the singer set by hand is never overwritten; the detected one is offered as a suggestion instead.
- Without Stems, it falls back to detecting singing in the original audio, which is less reliable.

**Open**

- Whether a constant offset is enough, or a speed factor is needed as well, for live versions and sped-up uploads. Only if item 3 doesn't already cover it.

## 3. Lyrics syncing for unsynced lyrics (research)

Genius and pasted Lyrics are Plain: no timing, so nothing scrolls. The goal is to line known text up against the Vocals Stem, line by line and possibly word by word. This is alignment, not transcription: Akapela never writes Lyrics from nothing.

Candidates to compare:

- **WhisperX:** Whisper plus wav2vec2 forced alignment. Strong word timings; Python and PyTorch.
- **stable-ts:** stabilised Whisper timestamps with an alignment mode for known text; Python.
- **whisper.cpp:** native, with word timestamps; no Python. Alignment of known text would need building on top.
- **Montreal Forced Aligner:** classic forced alignment; per-language acoustic models; Python/Kaldi.

Criteria: alignment quality on sung vocals, model size (downloaded into `cache/` like the separation model), a licence compatible with GPL-3.0 (ADR 0004), and whether it runs from Node or ONNX without bringing Python back into the image (ADR 0002's amendment removed it).

## 4. Memos

A place to record yourself with no Backing Track, like Voice Memos on a Mac or Sound Recorder on Windows, plus the live effects a singer wants. A Memo is its own thing, not a Take: it belongs to no Track, needs no import or Separation, and lives on its own page in the navigation.

What it does:

- **Record** with the big record button and level ring the Sing page has, monitoring through headphones, and the same mic processing switches.
- **Live effects** while recording and playing back: EQ, high-pass and low-pass filters, pitch shift, and reverb. Later, possibly pitch correction.
- **A list of Memos**, newest first, with name, date and length. Rename, delete, and search.
- **Playback** with a waveform, scrubbing, and trim at both ends.
- **Export** as WAV, FLAC or MP3, with the effects rendered in.

**Decided**

- Memos are separate from Takes and Tracks, and are called Memos, not Recordings: "recording" already describes making a Take on the Sing page. `CONTEXT.md` gets the term before any code.

**Open**

- Whether effects are baked in while recording or kept as settings over the raw audio, as Takes are (ADR 0006). Keeping the raw audio lets a singer change the EQ afterwards, and is the likely answer.
- How much of the Sing page's live chain (ADR 0003) can be reused as-is, and which effects are new: the EQ and pitch shift on a voice with no Backing Track.
- Whether Memos are on the server and shared like the rest of the Library, or kept on the device that made them.

## 5. A new layout for Settings

Settings is one long page of eleven cards: Language, Appearance, Default Lyrics Provider, Recording, Separation, Storage, Server, Library location, YouTube imports, Backup, and About. Two kinds of setting are mixed together: some are saved per device (Language, Appearance, Recording) and some change the Akapela everyone shares (Separation, Storage, Library, YouTube, Backup). Some cards appear only in the Desktop App.

Four layouts are mocked up for comparison, at desktop and phone size: <https://claude.ai/artifact/EW4Z2QzqGGMzsbeq6Zqh3T>

- **A. Side list.** Sections on the left (General, Singing, Vocal removal, Library, Desktop App, About), one at a time on the right. On a phone, a list you tap into.
- **B. Split by where it applies.** Two tabs: This device, and This Akapela.
- **C. One page with jump chips and search.** The same page, grouped, with chips that jump to a group and a box that filters cards.
- **D. Hub of summary tiles.** Tiles showing each section's current values, each opening a focused page.

The leading candidate is A, with B's scope tag on each section ("This device" or "Everyone on this Akapela") and D's one-line summaries under each item in the list.

**Open**

- The choice between them.
- Whether each section gets its own URL, so Help and error messages can link straight to it (A and D make that natural).

## 6. Separation options from Ultimate Vocal Remover

Bring UVR's separation options to Akapela, except where they're too heavy or don't make sense for karaoke. This list comes from exploring UVR 6 (`Anjok07/ultimatevocalremovergui`, branch `master` at `d0b7d2a`, December 2026). Its Download Center lists 158 models in 19 families: VR 33, MDX-Net 30, BS-Roformer 21, Mel-Band Roformer 14, other Roformers 14, Demucs v1 to v4 25, SCNet 8, MDX23C 3, and a handful of restoration families (Apollo, AudioSR, UniverSR, MedleyVox, a historical denoiser). Each model is tagged with what it's for: vocal, instrumental, **karaoke** (the lead vocal comes out and the backing vocals stay with the music), full band (4 or 6 stems), cleanup (reverb, echo, noise, crowd), or restore.

**The models to offer.** Grouped by what the singer gets, the way UVR tags them, rather than by file name. Settings and the model picker show the group and a plain description, never the file name alone.

*Now: they run in the MDX-Net pipeline Akapela already has* (`server/lib/separators/`). Each is a catalog entry, with its config checked against UVR's registry and the model's own input shape, as the first four were.

**Added:** Karaoke 2, Inst HQ 5, Voc FT and Kim Inst. **Still to do:** the two cleanup models. They don't produce an Instrumental and a Vocals Stem, so they need a cleanup step on the Track page first.

| Model | Gives the singer | Why it's worth offering |
|---|---|---|
| `UVR_MDXNET_KARA_2` (Karaoke 2) | Backing Track **with the backing vocals kept** | The most useful addition. Real karaoke tracks keep the harmonies; today every model strips them. |
| `UVR-MDX-NET-Inst_HQ_5` | Instrumental | The newest of the Inst HQ line we already ship (HQ 3 and 4). |
| `UVR-MDX-NET-Voc_FT` | Vocals | The cleanest MDX-Net vocal model, for a better Guide Vocal Stem. |
| `Kim_Inst` | Instrumental | An alternative when HQ 4 or 5 leaves artefacts on a song. |
| `Reverb_HQ_By_FoxJoy` | The Guide Vocal without the room's reverb | A cleanup step on a Stem, not a Separation of its own. |
| `UVR-MDX-NET_Crowd_HQ_1` | A live recording without the crowd | Cleanup, for live videos imported from YouTube. |

Already shipped and staying: `Inst_Main`, `Inst_HQ_3`, `Inst_HQ_4`, `Kim_Vocal_2`. The other MDX-Net models in UVR's catalog (Inst 1 to 3, HQ 1 and 2, MDX-NET 1 to 3, `9482`, Main, the `kuielab` four-stem set, and Karaoke 1, which Karaoke 2 replaces) are superseded and not worth a place in the picker.

*Next: they need the Roformer pipeline* (under Later), and are where the best quality is today. Each is hundreds of MB and slow on a CPU, so they're offered as "best quality" with an honest time estimate, and are at their best on a GPU.

| Model | Gives the singer | Licence (as UVR's catalog states it) |
|---|---|---|
| BS-Roformer Karaoke (anvuew) | Backing vocals kept, Roformer quality | GPL-3.0: compatible |
| Karaoke Mel-Band Roformer (aufr33 and viperx) | The same, the best-known karaoke model | Not stated |
| BS-Roformer-Viperx-1297 | Vocals and instrumental, the reference Roformer | Not stated |
| Mel-Band Roformer Kim | Vocals | Not stated |
| BS-Roformer HyperACE v2 Inst (unwa) | Instrumental | Not stated |
| Mel-Band Roformer Inst Flowers V10 (Gabox) | Instrumental | Not stated |
| Mel-Band Roformer Vocal Dereverb (XLANCE) | Guide Vocal cleanup | Not stated |

Left out: BS-Roformer Karaoke 3 Stem (CC BY-NC, not compatible with GPL-3.0), the instrument-specific models (guitar, keys, drums, choir SATB), and the mono-to-stereo and phantom-centre models, none of which help someone sing.

*Only if Stem Levels grows past Guide Vocal and Instrumental:* `htdemucs_ft` (Demucs v4, four stems: drums, bass, other, vocals) and `htdemucs_6s` (adds guitar and piano), for muting single instruments.

**Moderate: knobs on the pipeline we have.**

- **Overlap** (UVR offers Default, 0.25, 0.5, 0.75, 0.99) and **segment size**: the quality-for-time trade. Expose them as two or three named presets (Fast, Balanced, Best), not raw numbers.
- **Denoise** (UVR's `is_denoise`): runs the model on the mix and on its inverse and averages them. It costs double the time for a small cleanup.
- **Ensemble:** runs two or more models and merges them (Average, Max Spec, Min Spec), with UVR 6's per-model weights. The time adds up, so this belongs on a GPU, or as an explicit "best quality" choice with an honest time estimate.

**Heavy: new pipelines, each a project of its own.**

- **Roformer** (BS and Mel-Band): the "Next" models above. Already under Later. It depends on exporting the PyTorch models to ONNX first.
- **MDX23C, SCNet, Bandit:** the same problem as Roformer, with smaller catalogs and no model above that would justify one.
- **VR Architecture:** PyTorch `.pth` models with their own spectrogram pipeline. They're older, and MDX-Net and Roformer have overtaken them for vocals.

**Out of scope.** These are too heavy or not about karaoke: UVR's Audio Tools (AutoMashup, Matchering, Audio to MIDI, Apollo, AudioSR, UniverSR upscaling, the historical denoiser), MedleyVox (splits two voices, slow), Align Inputs and Phase Swapper. Akapela already does pitch and tempo changes live.

**Before shipping any of it**

- UVR's code is MIT, but every model carries its own licence: many have none stated, and some are CC BY-NC (for example BS-Roformer Karaoke 3 Stem). Each model needs checking against GPL-3.0 (ADR 0004), and each one we ship gets credited to its author.
- UVR's README says its names and logo aren't licensed to anyone else. Akapela credits UVR and its model authors but never uses the name or logo as its own.

## Later

In roughly this order:

- Converting an existing library to another Audio Format, as Jobs
- Batching chunks into one model call on a GPU (the model's batch dimension); on a CPU it gains nothing
- Roformer and the other non-MDX-Net Separation Model families, which each need a pipeline of their own
- AMD (ROCm) and Intel (OpenVINO) acceleration on Linux, each needing its own ONNX Runtime build and image
- Translating the Desktop shell's own strings (menus, dialogs, the first-launch chooser) and the Website
- Spotify playlists and albums over 100 songs, which the embed page doesn't list. There are two routes, and each works only for the singer's own playlists, because since February 2026 Spotify hands a playlist's songs to an app in Development Mode only if the logged-in user owns or collaborates on it:
  - **(b) "Log in with Spotify"** through a shared Akapela app, with OAuth and PKCE. It is limited to 5 users, and its owner needs Spotify Premium. Spotify only accepts an HTTPS or `http://127.0.0.1` redirect, so a Docker install reached over plain HTTP on the LAN can't complete the login.
  - **(c) A self-hoster's own Spotify app**, whose Client ID they paste in, like the Genius token. It needs Premium too, and it is the setup step people find most confusing.
- Deezer import
- SoundCloud import
- Automatic latency calibration
- YouTube video playback alongside the Backing Track
