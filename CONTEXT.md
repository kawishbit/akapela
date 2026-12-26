# Akapela

A self-hosted karaoke app. Import a song from YouTube or a file, get an instrumental with synced lyrics, adjust pitch and tempo, sing, and walk away with a mixed recording.

## Language

### Library

**Source**:
Where a Track's audio originally came from. Kinds: YouTube, Upload.
_Avoid_: Input, link, video

**Track**:
An entry in the library, created by importing one Source. Owns the original audio and everything derived from it.
_Avoid_: Song (reserved for the musical work identity), item, file

**Song**:
The musical work a Track represents: an artist and a title. Used to look up Lyrics. A Track has at most one confirmed Song, and no two Tracks have the same one — the same artist and title, exactly as written. A remaster whose title says so is a different Song.
_Avoid_: Metadata, match

**Backing Track**:
The audio you sing over. Whichever of the Track's audio files the Backing Source names.
_Avoid_: Instrumental (ambiguous with the Stem), beat, minus-one

**Backing Source**:
Which audio a Track's Backing Track is taken from: its original audio, or its Stems blended at the Stem Levels. Remembered per Track, and recorded on a Take so a Mix can reproduce — or deliberately depart from — what was sung to.
_Avoid_: Backing mode, stem toggle

**Stems**:
The outputs of vocal removal on a Track: a Vocals Stem and an Instrumental Stem. A Track has them only if vocal removal has been asked for; both are kept, and the original audio is never replaced by them.
_Avoid_: Separated audio, layers

**Stem Levels**:
How loud each Stem is in a Backing Track taken from Stems: the Guide Vocal and the Instrumental, each from silent to as separated. Only meaningful when the Backing Source is Stems. Remembered per Track, recorded on a Take as sung, and changeable on Review and for a Mix, since what the singer recorded does not depend on them.
_Avoid_: Mix levels, stem volume, balance

**Guide Vocal**:
The Vocals Stem as heard under a Backing Track, turned down or up so the singer can follow the original singer without singing over them. Never the singer's own voice, which is the Vocal of a Take.
_Avoid_: Backing vocal (harmonies, in music), vocal volume, reference track

**Separation**:
Running vocal removal on one Track: the Job that makes its Stems, and the state the Track carries while it runs, after it fails, and once it has finished. Asked for per Track, or once for every Track of a Playlist Import, rather than done on every import, since it costs minutes of CPU and a Track imported from a karaoke video needs none of it.
_Avoid_: Splitting, extraction, isolation

**Separation Model**:
The vocal-removal model a Separation runs, picked from a curated list with a default the singer can change. Recorded on the Stems it produced, so a Track can say which one made them and be separated again with another. Each has a friendly label, shown in the singer's Language, as well as its own name, which is never translated so it can still be looked up.
_Avoid_: Model (alone), quality, preset (a Preset is a bundle of Adjustments)

**Audio Format**:
The file format Akapela stores a Track's Backing Track master and Stems in: WAV, FLAC, or MP3, chosen in Settings. Takes, Mixes, and the original audio as delivered are not affected by it.
_Avoid_: Codec, quality, file type

**Playlist Import**:
Importing many Tracks at once from a Spotify playlist or album, or a YouTube or YouTube Music playlist. Each chosen entry becomes its own YouTube Source and Track. From Spotify, the Song is confirmed from Spotify's artist and title and the video is found by searching. From YouTube, the video is the entry itself, and a Song is confirmed only when YouTube names the artist and title. Whether every imported Track is then separated is chosen once for the whole import. The playlist itself is not kept; its Jobs only remember its name, so they can be followed and cancelled together.
_Avoid_: Bulk import, sync, batch

### Queue

**Queue**:
The ordered list of Queue Entries waiting to be sung. One per install, shared by every device using it.
_Avoid_: Playlist, setlist, Job queue (that is Jobs)

**Queue Entry**:
One place in the Queue: a Track, and optionally the name of who will sing it. The same Track can have several.
_Avoid_: Request, slot, item

**Up next**:
The prompt that offers the Queue's first Queue Entry when a turn at singing ends — on Review after a Take, or on the Track page after leaving the Sing screen without recording. It only offers: the singer chooses Sing or Not now, and nothing starts on its own. The prompt, not the entry it names.
_Avoid_: Next song, autoplay, now playing

### Lyrics

**Lyrics**:
Text attached to a Track. Either Synced, with a timestamp per line, or Plain, with no timing.
_Avoid_: Subtitles, captions

**Lyrics Provider**:
Where Lyrics were fetched from. One of LRCLIB, Genius, Manual.
_Avoid_: Lyrics source, API

**Lyrics Offset**:
A per-Track time shift applied to Synced Lyrics so they line up with a Backing Track whose intro differs from the studio version. Either set by the singer or detected by the app; a detected one never replaces one the singer set.
_Avoid_: Delay, sync correction

### Performance

**Adjustments**:
The playback settings applied to a Backing Track: pitch in semitones, tempo as a percentage, whether pitch and tempo are linked, the Effects, and the Effects Target. Pitch and tempo only ever reach the Backing Track. What you sing is recorded dry, so Adjustments shape what you sing over, never what you sang.
_Avoid_: Settings, filters, FX chain

**Effects**:
The part of Adjustments that colours a sound rather than its pitch or speed: a reverb and a low-pass filter. One set, always chosen together. Applied live while singing and again when a Mix is rendered, and the two sound the same.
_Avoid_: FX, processing, filters (a filter is one Effect, not the set)

**Effects Target**:
Which side of a Mix the Effects colour: the Vocal, the Backing Track, Both, or None. A Mix-time parameter like Backing Source — the recording itself is always dry, and the reverb is added on the way out (ADR 0003 amendment).
_Avoid_: Routing, send, bus, wet channel

**Preset**:
A named bundle of Adjustments, such as Slowed and Reverb.
_Avoid_: Mode, profile

**Take**:
One recorded attempt at singing a Track. Stores the dry vocal recording, the latency compensation, and the Adjustments in force at the time.
_Avoid_: Recording, session, attempt

**Mix**:
The rendered file combining a Take's vocal with its Backing Track under the Take's Adjustments.
_Avoid_: Export, render, output, bounce

**Monitoring**:
Hearing your own voice in headphones while recording a Take.
_Avoid_: Playback, feedback, loopback

### Memos

**Memo**:
A recording made with no Track behind it: an idea, a lyric line, a warm-up. It has a name, an optional note, and a trim, a start and end marked on it that never cut the recording. Its voice is kept dry; a Memo is not a Take and belongs to no Track.
_Avoid_: Recording, voice note, clip, Take

**Memo Sound**:
What shapes a Memo's voice: its pitch, EQ, high- and low-pass filters, and reverb. Heard live while recording and listening, changeable at any time, and rendered into the file only when the Memo is exported. Not Adjustments, which only ever reach a Backing Track, and not Effects.
_Avoid_: Effects, Adjustments, filters, FX

**Memo Preset**:
A named Memo Sound, such as Warm or Telephone. Kept apart from Presets, which bundle Adjustments.
_Avoid_: Preset (that is a Track's)

### Background work

**Job**:
A unit of long-running work the app runs itself, such as an import or producing a Mix. Moves through queued, running, and then succeeded, failed, or cancelled. Cancelled means the singer stopped it; whatever it was working on goes back to how it was before it was asked for. Jobs run one at a time per Lane, in the order they were created.
_Avoid_: Task, process, operation

**Lane**:
One of the three lines Jobs wait in, which run side by side: the heavy Lane for Separations, the playlist Lane for the imports a Playlist Import starts, and the light Lane for everything else (ADR 0012).
_Avoid_: Worker, queue, channel

### Interface

**Language**:
The language the app's words are shown in, and whose conventions its dates and numbers follow. Chosen per device, not per install: it follows the browser's language until the singer picks one, and picking one on a phone changes nothing on the TV. Lyrics, Track titles, and names the singer typed are never translated.
_Avoid_: Locale, translation, i18n

### Development

**App**:
The packaged Akapela you install on one device: Windows, macOS, Linux, or Android. It is either Standalone or Connected, and the singer chooses which on first launch.
_Avoid_: Desktop App, Electron app, native app, client, mobile app

**Standalone**:
An App working with a library of its own, on the device it runs on. Everything it does happens there, with no Server involved.
_Avoid_: Local mode, offline mode, this computer

**Connected**:
An App working against a Server's library instead of one of its own: the household's compose install, say. Connected, it keeps no library on the device; it records and plays on the device and keeps everything on the Server.
_Avoid_: Remote mode, client mode, thin client

**Server**:
The Akapela a self-hoster runs with compose: one library for the household, the Jobs that work on it, and the Web App. Connected Apps and browsers share it.
_Avoid_: Backend, instance, host, compose install (that is how it is run, not what it is)

**Web App**:
Akapela in a browser, served by a Server and working against its library. Singing in it needs the Server reached over `https://` or `localhost`, because a browser allows the microphone nowhere else.
_Avoid_: PWA, web client, site (the Website is something else)

**Dashboard**:
The standalone Aspire Dashboard that `z_dev -Telemetry` runs in Docker for local development: an OpenTelemetry collector with a UI for the app's traces and logs. Development only: it is not part of what a self-hoster deploys (ADR 0017).
_Avoid_: Console, admin, control panel

**Trace**:
One request followed through everything it caused: the API route that served it, and any Job it enqueued. Carried from the request to the Job as the `traceparent` stored on the Job. Development only, recorded only while a collector such as the Dashboard is configured (ADR 0017).
_Avoid_: Log, span tree, transaction

**Release**:
A tagged, published version of Akapela: a `vMAJOR.MINOR.PATCH` git tag with a GitHub Release carrying the Windows, macOS, and Linux App installers and the Android APK. What an App's update check compares against (ADR 0011).
_Avoid_: Version, build, artifact

**Update**:
A Release newer than the running App, offered to the singer when a desktop App launches. They can take it now, be asked again next launch, or skip that Release until a newer one appears. There is one stream of Releases, so there is no choice of what to be offered. An Android App is updated by Obtainium, not offered Updates; a Server is never offered one either, since it is rebuilt from newer source.
_Avoid_: Update channel, upgrade, patch

**Website**:
The public page at akapela.kawishbit.com where a singer downloads the App for the latest Release. It is not the app and serves no part of it.
_Avoid_: Landing page, homepage, download page, docs site
