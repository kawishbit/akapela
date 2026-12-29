//! The persistent player: one Track loaded at a time, played through the
//! engine, so a Backing Track started on the Track page can be paused from
//! the Library. The floating player bar shows it while a Track is loaded.

use std::time::Duration;

use akapela_core::i18n::ErrorText;
use akapela_core::prefs::clamp_volume;
use akapela_core::{Adjustments, Audio, Track, TrackId};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::{use_prefs, use_t};

/// What the player bar needs to know about the Track it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerTrack {
    pub id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    pub cover_url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerState {
    pub track: Option<PlayerTrack>,
    /// Fetching and decoding the Backing Track.
    pub loading: bool,
    pub error: Option<ErrorText>,
    pub playing: bool,
    /// Song time: the position within the Backing Track as recorded, whatever the tempo.
    pub position_ms: i64,
    pub duration_ms: i64,
    pub adjustments: Adjustments,
    /// The last failure to remember the Adjustments on the Track; playback carries on regardless.
    pub save_error: Option<ErrorText>,
}

impl PlayerState {
    /// Whether the player holds this Track.
    pub fn holds(&self, id: &TrackId) -> bool {
        self.track.as_ref().is_some_and(|track| &track.id == id)
    }

    /// Whether play, pause and the seek bar do anything.
    pub fn seekable(&self) -> bool {
        self.track.is_some() && !self.loading && self.error.is_none()
    }
}

/// The microphone as the engine last reported it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputStatus {
    /// What the open microphone is called; empty while none is open.
    pub device: String,
    /// Why no microphone is open, natively.
    pub error: Option<String>,
    pub can_monitor: bool,
    pub recording: bool,
    /// The level since the last poll, 0..=1.
    pub peak: f32,
    pub rms: f32,
    /// How much has been captured so far, while recording.
    pub recorded_ms: i64,
}

/// The engine the player drives: cpal on this device, the AudioWorklet in a
/// browser. The Review screen borrows it while the player holds nothing.
#[derive(Clone)]
pub(crate) struct Sound {
    #[cfg(not(target_arch = "wasm32"))]
    engine: akapela_audio::Engine,
    #[cfg(target_arch = "wasm32")]
    engine: akapela_audio::WebEngine,
}

impl Sound {
    pub(crate) fn load(&self, audio: Audio, adjustments: Adjustments) {
        #[cfg(not(target_arch = "wasm32"))]
        self.engine.load(audio, adjustments.stretch());
        #[cfg(target_arch = "wasm32")]
        {
            self.engine.load(audio);
            self.engine.adjust(adjustments.stretch());
        }
        self.engine.set_effects(adjustments.backing_effects());
    }

    pub(crate) fn play(&self) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.engine.play();
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        self.engine.play()
    }

    /// A Memo, ready to play through its Memo Sound from the start.
    pub(crate) fn load_memo(&self, audio: Audio, settings: akapela_dsp::MemoSettings) {
        #[cfg(not(target_arch = "wasm32"))]
        self.engine.load(audio, settings.stretch);
        #[cfg(target_arch = "wasm32")]
        {
            self.engine.load(audio);
            self.engine.adjust(settings.stretch);
        }
        self.set_memo_sound(settings);
    }

    /// A Memo Sound, heard within the next block.
    pub(crate) fn set_memo_sound(&self, settings: akapela_dsp::MemoSettings) {
        self.engine.adjust(settings.stretch);
        self.engine.set_tone(settings.tone);
        self.engine.set_effects(settings.effects);
    }

    /// Back to the voice as it is, for whatever plays next.
    pub(crate) fn clear_memo_sound(&self) {
        self.engine.set_tone(akapela_dsp::Tone::NEUTRAL);
        self.engine.set_monitor_sound(None);
    }

    /// Monitoring through a Memo Sound while a Memo is recorded.
    pub(crate) fn set_monitor_sound(&self, sound: Option<(akapela_dsp::Tone, akapela_dsp::Effects)>) {
        self.engine.set_monitor_sound(sound);
    }

    /// Pitch, tempo and the Backing Track's Effects, heard within the next block.
    pub(crate) fn adjust(&self, adjustments: Adjustments) {
        self.engine.adjust(adjustments.stretch());
        self.engine.set_effects(adjustments.backing_effects());
    }

    pub(crate) fn pause(&self) {
        self.engine.pause();
    }

    pub(crate) fn stop(&self) {
        self.engine.stop();
    }

    pub(crate) fn seek(&self, seconds: f64) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.engine.seek(seconds);
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        self.engine.seek(seconds)
    }

    fn set_volume(&self, volume: f64) {
        self.engine.set_volume(volume as f32);
    }

    pub(crate) fn status(&self) -> akapela_audio::Status {
        self.engine.status()
    }

    /// A Take's vocal made ready for this output. Resampling takes a while,
    /// so natively it runs off the page's thread.
    pub(crate) async fn prepare_vocal(
        &self,
        vocal: akapela_audio::Vocal,
    ) -> Result<std::sync::Arc<akapela_audio::PreparedVocal>, String> {
        let rate = self.engine.output_rate();
        if rate == 0 {
            return Err("no output device".into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            tokio::task::spawn_blocking(move || akapela_audio::PreparedVocal::new(vocal, rate))
                .await
                .map_err(|e| e.to_string())?
        }
        #[cfg(target_arch = "wasm32")]
        akapela_audio::PreparedVocal::new(vocal, rate)
    }

    /// Plays a prepared vocal over the Backing Track, or none.
    pub(crate) fn load_vocal(&self, vocal: Option<std::sync::Arc<akapela_audio::PreparedVocal>>) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.engine.load_vocal(vocal);
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        self.engine.load_vocal(vocal)
    }

    /// The nudge, the gains and the vocal's Effects, heard within a block.
    pub(crate) fn set_vocal_mix(&self, mix: akapela_audio::VocalMix) {
        self.engine.set_vocal_mix(mix);
    }
}

/// A recorded Take as the engine hands it over.
pub type CapturedTake = akapela_audio::Take;

/// The Backing Track's master, decoded: on this device by the Library, in a
/// browser by the browser's own decoder.
pub(crate) async fn load_backing(backend: &AppBackend, id: TrackId) -> akapela_core::Result<Audio> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        akapela_core::Backend::backing(backend, id).await
    }
    #[cfg(target_arch = "wasm32")]
    {
        let AppBackend::Remote(remote) = backend;
        let bytes = remote.audio_file(&id, akapela_core::TrackAudioFile::Original).await?;
        akapela_audio::WebEngine::decode(bytes).await.map_err(akapela_core::Error::unexpected)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Player {
    pub state: Signal<PlayerState>,
    sound: CopyValue<Sound>,
    /// Bumped by every `open` and `close`, so a load that finishes after the
    /// singer moved on to another Track is dropped.
    generation: CopyValue<u64>,
    /// Adjustments changed but not yet remembered on their Track.
    pending: CopyValue<Option<PendingSave>>,
    /// Bumped by every change, so only the last one in a burst is saved.
    changes: CopyValue<u64>,
    /// The microphone, for the Sing screen's level ring and choices.
    pub input: Signal<InputStatus>,
}

/// Adjustments to remember on a Track, once the singer stops moving them.
#[derive(Clone)]
struct PendingSave {
    backend: AppBackend,
    id: TrackId,
    adjustments: Adjustments,
    t: akapela_core::i18n::Translator,
}

/// How long after the last change the Adjustments are saved.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

/// Creates the player for the whole window. Needs the backend in context
/// and, on this device, the engine.
pub fn use_player_provider() -> Player {
    #[cfg(not(target_arch = "wasm32"))]
    let engine = use_context::<akapela_audio::Engine>();
    #[cfg(target_arch = "wasm32")]
    let engine = use_hook(akapela_audio::WebEngine::new);
    let prefs = use_prefs();
    let player = use_context_provider(|| Player {
        state: Signal::new(PlayerState::default()),
        sound: CopyValue::new(Sound { engine }),
        generation: CopyValue::new(0),
        pending: CopyValue::new(None),
        changes: CopyValue::new(0),
        input: Signal::new(InputStatus::default()),
    });
    use_hook(move || player.sound.read().set_volume(prefs.peek().volume));

    // Follow the engine: the playhead while playing, and the end of the song.
    let t = use_t();
    use_future(move || async move {
        loop {
            player.follow(&t);
            let busy = player.state.peek().playing || player.input.peek().recording;
            let every = if busy { 50 } else { 200 };
            crate::timer::sleep(Duration::from_millis(every)).await;
        }
    });
    player
}

pub fn use_player() -> Player {
    use_context::<Player>()
}

impl Player {
    fn follow(mut self, t: &akapela_core::i18n::Translator) {
        let status = self.sound.read().status();
        let input = InputStatus {
            device: status.input_device.clone(),
            error: status.input_error.clone(),
            can_monitor: status.can_monitor,
            recording: status.recording,
            peak: status.input_peak,
            rms: status.input_rms,
            recorded_ms: (status.recorded_seconds * 1000.0).round() as i64,
        };
        if *self.input.peek() != input {
            self.input.set(input);
        }
        let current = self.state.peek().clone();
        if current.track.is_none() || current.loading || current.error.is_some() {
            return;
        }
        if let Some(details) = status.error {
            self.sound.read().stop();
            let mut state = self.state.write();
            state.error = Some(ErrorText { message: t.t("player.engineFailed"), details: Some(details) });
            state.playing = false;
            return;
        }
        let position_ms = (status.position_seconds * 1000.0).round() as i64;
        let position_ms = position_ms.min(current.duration_ms);
        if status.playing != current.playing || position_ms != current.position_ms {
            let mut state = self.state.write();
            state.playing = status.playing;
            state.position_ms = position_ms;
        }
    }

    /// Makes a ready Track the player's current one and loads its Backing
    /// Track, without starting playback. Opening the Track it already holds
    /// only refreshes what the bar shows.
    pub fn open(mut self, backend: &AppBackend, track: &Track, t: akapela_core::i18n::Translator) {
        let display = PlayerTrack {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            cover_url: backend.cover_url(track),
        };
        if self.state.peek().holds(&track.id) && self.state.peek().error.is_none() {
            if self.state.peek().track.as_ref() != Some(&display) {
                self.state.write().track = Some(display);
            }
            return;
        }
        self.flush_save();
        self.sound.read().stop();
        *self.generation.write() += 1;
        let generation = *self.generation.peek();
        self.state.set(PlayerState {
            track: Some(display),
            loading: true,
            duration_ms: track.duration_ms.unwrap_or(0),
            adjustments: track.adjustments,
            ..PlayerState::default()
        });
        let (backend, id) = (backend.clone(), track.id.clone());
        spawn(async move {
            let loaded = load_backing(&backend, id).await;
            if *self.generation.peek() != generation {
                return;
            }
            match loaded {
                Ok(audio) => {
                    let duration_ms = (audio.seconds() * 1000.0).round() as i64;
                    // Whatever the singer moved while it loaded.
                    let adjustments = self.state.peek().adjustments;
                    self.sound.read().load(audio, adjustments);
                    let mut state = self.state.write();
                    state.duration_ms = duration_ms;
                    state.loading = false;
                }
                Err(error) => {
                    let mut state = self.state.write();
                    state.error = Some(t.describe_error(&error, Some(&t.t("player.loadFailed"))));
                    state.loading = false;
                }
            }
        });
    }

    /// Plays from where it was paused. Call from a click: a browser only
    /// starts audio after one.
    pub fn play(mut self, t: akapela_core::i18n::Translator) {
        if !self.state.peek().seekable() {
            return;
        }
        match self.sound.read().play() {
            Ok(()) => self.state.write().playing = true,
            Err(details) => {
                self.state.write().error =
                    Some(ErrorText { message: t.t("player.engineFailed"), details: Some(details) })
            }
        }
    }

    pub fn pause(mut self) {
        self.sound.read().pause();
        self.state.write().playing = false;
    }

    pub fn toggle(self, t: akapela_core::i18n::Translator) {
        if self.state.peek().playing { self.pause() } else { self.play(t) }
    }

    /// Moves the playhead, in song time.
    pub fn seek(mut self, position_ms: i64, t: akapela_core::i18n::Translator) {
        if !self.state.peek().seekable() {
            return;
        }
        let clamped = position_ms.clamp(0, self.state.peek().duration_ms);
        self.state.write().position_ms = clamped;
        if let Err(details) = self.sound.read().seek(clamped as f64 / 1000.0) {
            self.state.write().error = Some(ErrorText { message: t.t("player.engineFailed"), details: Some(details) });
        }
    }

    /// How loud the Backing Track plays, at once and with no reload. A
    /// listening preference remembered on this device, never on the Track.
    pub fn set_volume(self, mut prefs: Signal<akapela_core::prefs::DevicePrefs>, volume: f64) {
        let volume = clamp_volume(volume);
        self.sound.read().set_volume(volume);
        prefs.write().volume = volume;
    }

    /// Changes the Adjustments live, and remembers them on the Track shortly
    /// after the last change.
    pub fn set_adjustments(
        mut self,
        backend: &AppBackend,
        adjustments: Adjustments,
        t: akapela_core::i18n::Translator,
    ) {
        let Some(id) = self.state.peek().track.as_ref().map(|track| track.id.clone()) else { return };
        if self.state.peek().adjustments == adjustments {
            return;
        }
        self.state.write().adjustments = adjustments;
        self.sound.read().adjust(adjustments);
        *self.pending.write() = Some(PendingSave { backend: backend.clone(), id, adjustments, t });
        *self.changes.write() += 1;
        let change = *self.changes.peek();
        spawn(async move {
            crate::timer::sleep(SAVE_DEBOUNCE).await;
            if *self.changes.peek() == change {
                self.flush_save();
            }
        });
    }

    /// Saves any Adjustments still waiting, now.
    fn flush_save(mut self) {
        let Some(save) = self.pending.write().take() else { return };
        spawn(async move {
            let saved = akapela_core::Backend::set_adjustments(&save.backend, save.id.clone(), save.adjustments).await;
            if !self.state.peek().holds(&save.id) {
                return;
            }
            self.state.write().save_error = saved.err().map(|error| {
                let reason = save.t.describe_error(&error, None);
                ErrorText {
                    message: save.t.with("track.adjustmentsNotSaved", &[("reason", reason.message.as_str().into())]),
                    details: reason.details,
                }
            });
        });
    }

    /// Starts capturing a Take, from where the Backing Track stands.
    pub fn start_capture(self) {
        self.sound.read().engine.record();
    }

    /// Ends the Take being captured and hands it over; `None` when nothing was.
    pub async fn stop_capture(self) -> Option<CapturedTake> {
        let engine = self.sound.read().engine.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            tokio::task::spawn_blocking(move || engine.stop_recording()).await.ok().flatten()
        }
        #[cfg(target_arch = "wasm32")]
        engine.stop_recording()
    }

    /// Hears the microphone through a Memo Sound's Tone and Effects while
    /// monitoring, or as it is with `None`.
    pub fn set_monitor_sound(self, sound: Option<(akapela_dsp::Tone, akapela_dsp::Effects)>) {
        self.sound.read().set_monitor_sound(sound);
    }

    /// Ends a Take nobody will save, without waiting for it.
    pub fn discard_capture(self) {
        let engine = self.sound.read().engine.clone();
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || engine.stop_recording());
        #[cfg(target_arch = "wasm32")]
        engine.stop_recording();
    }

    /// Hears the microphone through the output while a Take is sung.
    pub fn set_monitoring(self, on: bool) {
        self.sound.read().engine.set_monitoring(on);
    }

    /// Switches to the microphone named `id`; `None` is the system's default.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn select_input(self, id: Option<String>) {
        self.sound.read().engine.select_input(id);
    }

    /// Opens the microphone `id`, or the browser's choice, with or without
    /// the browser's voice processing. Answers with the id it opened.
    #[cfg(target_arch = "wasm32")]
    pub async fn open_microphone(
        self,
        id: Option<String>,
        processing: bool,
    ) -> Result<Option<String>, akapela_audio::MicrophoneError> {
        let engine = self.sound.read().engine.clone();
        engine.open_microphone(id.as_deref(), processing).await
    }

    /// Lets the microphone go, so the browser stops showing it in use.
    #[cfg(target_arch = "wasm32")]
    pub fn close_microphone(self) {
        self.sound.read().engine.close_microphone();
    }

    /// The engine, for the Review screen: it drops the player's Track
    /// first, since one engine owns the speakers at a time.
    pub(crate) fn lend_sound(self) -> Sound {
        self.close();
        self.sound.read().clone()
    }

    /// Drops the current Track: it was deleted.
    pub fn close(mut self) {
        if self.state.peek().track.is_none() {
            return;
        }
        self.flush_save();
        self.sound.read().stop();
        *self.generation.write() += 1;
        self.state.set(PlayerState::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(id: &str) -> PlayerState {
        PlayerState {
            track: Some(PlayerTrack {
                id: TrackId(id.into()),
                title: "Yesterday".into(),
                artist: None,
                cover_url: String::new(),
            }),
            ..PlayerState::default()
        }
    }

    #[test]
    fn the_player_holds_only_its_own_track() {
        assert!(holding("a").holds(&TrackId("a".into())));
        assert!(!holding("a").holds(&TrackId("b".into())));
        assert!(!PlayerState::default().holds(&TrackId("a".into())));
    }

    #[test]
    fn nothing_plays_while_loading_after_a_failure_or_with_nothing_loaded() {
        assert!(holding("a").seekable());
        assert!(!PlayerState { loading: true, ..holding("a") }.seekable());
        assert!(
            !PlayerState { error: Some(ErrorText { message: "x".into(), details: None }), ..holding("a") }.seekable()
        );
        assert!(!PlayerState::default().seekable());
    }
}
