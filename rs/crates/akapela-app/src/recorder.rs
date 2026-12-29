//! Recording a Take on the Sing screen: the microphone and its choices, the
//! countdown, capture through the player's own engine, and the save. Capture
//! and the Backing Track run in one engine, so the vocal is placed by the
//! song position it began at (ADR 0006).

use std::time::Duration;

use akapela_audio::InputDevice;
use akapela_core::i18n::{ErrorText, Translator};
use akapela_core::prefs::DevicePrefs;
use akapela_core::{Adjustments, Backend, BackingSource, NewTake, StemLevels, Take, Track, TrackId};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::player::{Player, use_player};

/// How long the countdown runs before the Backing Track and capture start.
pub const COUNTDOWN_SECONDS: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicPermission {
    Unrequested,
    Requesting,
    Granted,
    Denied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordPhase {
    Idle,
    CountingDown,
    Recording,
    /// Collecting the last of the Take from the engine.
    Encoding,
    Uploading,
    Done,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecorderState {
    pub permission: MicPermission,
    pub devices: Vec<InputDevice>,
    pub selected: Option<String>,
    /// The browser's echo cancellation, noise suppression and auto gain.
    pub processing: bool,
    pub monitoring: bool,
    pub phase: RecordPhase,
    pub countdown: u8,
    pub error: Option<ErrorText>,
    pub saved_take: Option<Take>,
}

impl RecorderState {
    /// Whether the regular transport is free: while counting down and
    /// recording, play and pause are the recorder's.
    pub fn transport_available(&self) -> bool {
        !matches!(self.phase, RecordPhase::CountingDown | RecordPhase::Recording)
    }
}

/// What was in force when the Take began; it keeps these whatever changes after.
#[derive(Clone)]
struct Sung {
    track_id: TrackId,
    start_position_ms: i64,
    adjustments: Adjustments,
    backing_source: BackingSource,
    stem_levels: StemLevels,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Recorder {
    pub state: Signal<RecorderState>,
    player: Player,
    sung: CopyValue<Option<Sung>>,
    /// The Take whose save failed, kept so a retry does not re-record it.
    pending: CopyValue<Option<(TrackId, NewTake)>>,
    /// Bumped to call off a countdown in progress.
    countdown_run: CopyValue<u64>,
}

/// A rough 0..=1 reading for the level ring: peak moves it, RMS keeps it
/// from looking silent between peaks.
pub fn meter_fraction(peak: f32, rms: f32) -> f64 {
    (peak.max(rms * 1.4) as f64).clamp(0.0, 1.0)
}

/// What a microphone is called in the list: its own name, or its place.
pub fn device_label(device: &InputDevice, index: usize, t: Translator) -> String {
    if device.label.is_empty() {
        t.with("record.microphoneN", &[("n", (index as i64 + 1).into())])
    } else {
        device.label.clone()
    }
}

/// Why the microphone could not be opened, in the words that say what to do.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn microphone_failure(error: &akapela_audio::MicrophoneError, t: Translator) -> ErrorText {
    use akapela_audio::MicrophoneError;
    match error {
        MicrophoneError::Refused => ErrorText { message: t.t("record.micRefused"), details: None },
        MicrophoneError::NotFound => ErrorText { message: t.t("record.noMic"), details: None },
        MicrophoneError::Failed(details) => {
            ErrorText { message: t.t("record.micFailed"), details: Some(details.clone()) }
        }
    }
}

/// The recorder for one visit to the Sing screen. Leaving lets the
/// microphone go and throws away a Take still being recorded.
pub fn use_recorder(processing: bool, monitoring: bool) -> Recorder {
    let player = use_player();
    let recorder = use_hook(|| Recorder {
        state: Signal::new(RecorderState {
            // Natively the microphone needs no asking: the engine opened it.
            permission: if cfg!(target_arch = "wasm32") { MicPermission::Unrequested } else { MicPermission::Granted },
            devices: Vec::new(),
            selected: None,
            processing,
            monitoring,
            phase: RecordPhase::Idle,
            countdown: 0,
            error: None,
            saved_take: None,
        }),
        player,
        sung: CopyValue::new(None),
        pending: CopyValue::new(None),
        countdown_run: CopyValue::new(0),
    });
    use_drop(move || recorder.destroy());
    recorder
}

impl Recorder {
    /// Natively: switches to the microphone last chosen on this device and
    /// lists the others. The engine already opened the default one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn prepare(mut self, prefs: Signal<DevicePrefs>) {
        let remembered = prefs.peek().microphone.clone();
        if let Some(name) = remembered.clone() {
            self.player.select_input(Some(name));
        }
        self.state.write().selected = remembered;
        spawn(async move {
            let devices = tokio::task::spawn_blocking(akapela_audio::Engine::input_devices).await.unwrap_or_default();
            self.state.write().devices = devices;
        });
    }

    /// In a browser: asks for the microphone, the one last chosen on this
    /// device if it is still there, then lists the others.
    #[cfg(target_arch = "wasm32")]
    pub fn enable_microphone(mut self, prefs: Signal<DevicePrefs>, t: Translator) {
        if self.state.peek().permission == MicPermission::Requesting {
            return;
        }
        {
            let mut state = self.state.write();
            state.permission = MicPermission::Requesting;
            state.error = None;
        }
        let (remembered, processing) = (prefs.peek().microphone.clone(), self.state.peek().processing);
        spawn(async move {
            let opened = match self.player.open_microphone(remembered.clone(), processing).await {
                // The remembered one is gone: whichever the browser picks.
                Err(akapela_audio::MicrophoneError::NotFound) if remembered.is_some() => {
                    self.player.open_microphone(None, processing).await
                }
                other => other,
            };
            match opened {
                Ok(id) => {
                    let devices = akapela_audio::WebEngine::input_devices().await;
                    let mut state = self.state.write();
                    state.permission = MicPermission::Granted;
                    state.selected = id;
                    state.devices = devices;
                }
                Err(error) => {
                    let mut state = self.state.write();
                    state.permission = MicPermission::Denied;
                    state.error = Some(microphone_failure(&error, t));
                }
            }
        });
    }

    /// Switches the microphone, remembered for next time on this device.
    pub fn select_device(mut self, id: String, mut prefs: Signal<DevicePrefs>, t: Translator) {
        if self.state.peek().selected.as_deref() == Some(id.as_str()) || self.state.peek().phase != RecordPhase::Idle {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = t;
            self.player.select_input(Some(id.clone()));
            self.state.write().selected = Some(id.clone());
            prefs.write().microphone = Some(id);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let processing = self.state.peek().processing;
            spawn(async move {
                match self.player.open_microphone(Some(id.clone()), processing).await {
                    Ok(opened) => {
                        self.state.write().selected = opened.or(Some(id.clone()));
                        prefs.write().microphone = Some(id);
                    }
                    Err(error) => self.state.write().error = Some(microphone_failure(&error, t)),
                }
            });
        }
    }

    /// Turns the browser's voice processing on or off, reopening the microphone.
    #[cfg(target_arch = "wasm32")]
    pub fn set_processing(mut self, on: bool, t: Translator) {
        if on == self.state.peek().processing || self.state.peek().phase != RecordPhase::Idle {
            return;
        }
        self.state.write().processing = on;
        let selected = self.state.peek().selected.clone();
        spawn(async move {
            if let Err(error) = self.player.open_microphone(selected, on).await {
                self.state.write().error = Some(microphone_failure(&error, t));
            }
        });
    }

    pub fn set_monitoring(mut self, on: bool) {
        self.state.write().monitoring = on;
    }

    /// Counts down, then starts the Backing Track and capture together, from
    /// where the song stands.
    pub fn start(mut self, track: &Track, t: Translator) {
        if self.state.peek().phase != RecordPhase::Idle || self.state.peek().permission != MicPermission::Granted {
            return;
        }
        let player = self.player.state.peek().clone();
        if !player.holds(&track.id) || !player.seekable() {
            self.state.write().error = Some(ErrorText { message: t.t("record.notLoaded"), details: None });
            return;
        }
        *self.sung.write() = Some(Sung {
            track_id: track.id.clone(),
            start_position_ms: player.position_ms,
            adjustments: player.adjustments,
            backing_source: track.backing_source,
            stem_levels: track.stem_levels,
        });
        if player.playing {
            self.player.pause();
        }
        {
            let mut state = self.state.write();
            state.error = None;
            state.phase = RecordPhase::CountingDown;
            state.countdown = COUNTDOWN_SECONDS;
        }
        *self.countdown_run.write() += 1;
        let run = *self.countdown_run.peek();
        spawn(async move {
            loop {
                crate::timer::sleep(Duration::from_secs(1)).await;
                if *self.countdown_run.peek() != run || self.state.peek().phase != RecordPhase::CountingDown {
                    return;
                }
                let left = self.state.peek().countdown.saturating_sub(1);
                self.state.write().countdown = left;
                if left == 0 {
                    break;
                }
            }
            self.player.set_monitoring(self.state.peek().monitoring);
            self.player.start_capture();
            self.player.play(t);
            self.state.write().phase = RecordPhase::Recording;
        });
    }

    /// Starts a Memo at once: there is no countdown and nothing to sing over.
    pub fn start_memo(mut self) {
        if self.state.peek().phase != RecordPhase::Idle || self.state.peek().permission != MicPermission::Granted {
            return;
        }
        *self.sung.write() = None;
        self.state.write().error = None;
        self.player.set_monitoring(self.state.peek().monitoring);
        self.player.start_capture();
        self.state.write().phase = RecordPhase::Recording;
    }

    /// Ends the Memo and hands its audio over; `None` when nothing was captured.
    pub async fn finish_memo(mut self) -> Option<akapela_core::Audio> {
        if self.state.peek().phase != RecordPhase::Recording {
            return None;
        }
        self.player.set_monitoring(false);
        self.state.write().phase = RecordPhase::Encoding;
        let captured = self.player.stop_capture().await;
        self.state.write().phase = RecordPhase::Idle;
        captured.map(|take| take.audio).filter(|audio| audio.frames() > 0)
    }

    /// Calls off a countdown without recording anything.
    pub fn cancel_countdown(mut self) {
        if self.state.peek().phase != RecordPhase::CountingDown {
            return;
        }
        *self.countdown_run.write() += 1;
        self.state.write().phase = RecordPhase::Idle;
    }

    /// Stops and throws the Take away, then puts the Backing Track back
    /// where it began, so the next Take tries the same part again.
    pub fn cancel(mut self, t: Translator) {
        if self.state.peek().phase != RecordPhase::Recording {
            return;
        }
        self.player.pause();
        self.player.set_monitoring(false);
        self.player.discard_capture();
        {
            let mut state = self.state.write();
            state.error = None;
            state.phase = RecordPhase::Idle;
        }
        if let Some(sung) = self.sung.peek().as_ref() {
            self.player.seek(sung.start_position_ms, t);
        }
    }

    /// Stops, and saves the Take.
    pub fn stop(mut self, backend: AppBackend, t: Translator) {
        if self.state.peek().phase != RecordPhase::Recording {
            return;
        }
        self.player.pause();
        self.player.set_monitoring(false);
        self.state.write().phase = RecordPhase::Encoding;
        spawn(async move {
            let captured = self.player.stop_capture().await;
            let Some(sung) = self.sung.peek().clone() else { return };
            let Some(captured) = captured.filter(|take| take.audio.frames() > 0) else {
                let mut state = self.state.write();
                state.error = Some(ErrorText { message: t.t("record.captureStopped"), details: None });
                state.phase = RecordPhase::Error;
                return;
            };
            let take = NewTake {
                audio: captured.audio,
                start_position_seconds: sung.start_position_ms as f64 / 1000.0,
                adjustments: sung.adjustments,
                backing_source: sung.backing_source,
                stem_levels: sung.stem_levels,
            };
            *self.pending.write() = Some((sung.track_id, take));
            self.upload(backend, t);
        });
    }

    fn upload(mut self, backend: AppBackend, t: Translator) {
        let Some((id, take)) = self.pending.peek().clone() else { return };
        {
            let mut state = self.state.write();
            state.phase = RecordPhase::Uploading;
            state.error = None;
        }
        spawn(async move {
            match backend.save_take(id, take).await {
                Ok(saved) => {
                    *self.pending.write() = None;
                    let mut state = self.state.write();
                    state.saved_take = Some(saved);
                    state.phase = RecordPhase::Done;
                }
                Err(error) => {
                    let mut state = self.state.write();
                    state.error = Some(t.describe_error(&error, Some(&t.t("record.uploadFailed"))));
                    state.phase = RecordPhase::Error;
                }
            }
        });
    }

    /// Saves the Take whose save failed again, without re-recording it.
    pub fn retry(self, backend: AppBackend, t: Translator) {
        if self.pending.peek().is_some() {
            self.upload(backend, t);
        }
    }

    /// Clears a confirmation or a failure, ready for another Take.
    pub fn dismiss(mut self) {
        *self.pending.write() = None;
        let mut state = self.state.write();
        state.phase = RecordPhase::Idle;
        state.saved_take = None;
        state.error = None;
    }

    fn destroy(mut self) {
        *self.countdown_run.write() += 1;
        if self.state.peek().phase == RecordPhase::Recording {
            self.player.discard_capture();
        }
        self.player.set_monitoring(false);
        #[cfg(target_arch = "wasm32")]
        self.player.close_microphone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akapela_core::i18n::Language;

    #[test]
    fn the_ring_follows_the_peak_with_the_rms_holding_it_up_between_peaks() {
        assert_eq!(meter_fraction(0.5, 0.1), 0.5);
        assert!((meter_fraction(0.2, 0.5) - 0.7).abs() < 1e-6);
        assert_eq!(meter_fraction(1.5, 0.0), 1.0);
    }

    #[test]
    fn a_microphone_with_no_name_is_called_by_its_place() {
        let t = Translator::new(Language::En);
        let unnamed = InputDevice { id: "abc".into(), label: String::new() };
        let named = InputDevice { id: "abc".into(), label: "USB Mic".into() };
        assert_eq!(device_label(&unnamed, 1, t), "Microphone 2");
        assert_eq!(device_label(&named, 0, t), "USB Mic");
    }

    #[test]
    fn a_refused_or_missing_microphone_says_what_to_do() {
        let t = Translator::new(Language::En);
        assert_eq!(microphone_failure(&akapela_audio::MicrophoneError::Refused, t).message, t.t("record.micRefused"));
        assert_eq!(microphone_failure(&akapela_audio::MicrophoneError::NotFound, t).message, t.t("record.noMic"));
        let other = microphone_failure(&akapela_audio::MicrophoneError::Failed("boom".into()), t);
        assert_eq!((other.message, other.details), (t.t("record.micFailed"), Some("boom".into())));
    }

    #[test]
    fn the_transport_is_the_recorders_while_counting_down_and_recording() {
        let state = |phase| RecorderState {
            permission: MicPermission::Granted,
            devices: Vec::new(),
            selected: None,
            processing: false,
            monitoring: false,
            phase,
            countdown: 0,
            error: None,
            saved_take: None,
        };
        assert!(state(RecordPhase::Idle).transport_available());
        assert!(!state(RecordPhase::CountingDown).transport_available());
        assert!(!state(RecordPhase::Recording).transport_available());
        assert!(state(RecordPhase::Uploading).transport_available());
    }
}
