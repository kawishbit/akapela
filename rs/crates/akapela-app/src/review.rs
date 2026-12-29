//! Reviewing a Take: its dry vocal over the Backing Track, on one clock,
//! with the nudge, the two gains, backing pitch and the Effects saved back
//! onto the Take as they change. Tempo is locked to what it was sung at.
//!
//! The screen borrows the player's engine, since one engine owns the
//! speakers at a time; the player lets its Track go while a Take is reviewed.

use std::time::Duration;

use akapela_audio::VocalMix;
use akapela_core::format::{
    format_gain, format_latency_nudge, format_lowpass_hz, format_pitch, format_reverb_amount, format_tempo,
};
use akapela_core::i18n::{ErrorText, Translator};
use akapela_core::song_time::{take_elapsed_at, take_song_position};
use akapela_core::{
    Adjustments, Backend, BackingSource, EffectsTarget, GAIN_MAX, GAIN_MIN, LATENCY_NUDGE_MS_MAX, LATENCY_NUDGE_MS_MIN,
    LOWPASS_HZ_MAX, LOWPASS_HZ_MIN, MixRequest, PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN, REVERB_AMOUNT_MAX,
    REVERB_AMOUNT_MIN, SeparationState, StemLevels, Take, TakeId, TakeReviewUpdate, Track, TrackId,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::clock;
use crate::dates::format_date;
use crate::device::{use_prefs, use_t};
use crate::icons::IconName;
use crate::player::{Sound, use_player};
use crate::shell::Screen;
use crate::ui::{ConfirmDialog, ErrorMessage, Eyebrow, Icon, range_fill_percent};

/// How long after the last change the review is saved.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
/// Slider steps for the low-pass, log-scaled onto its range.
const LOWPASS_SLIDER_MAX: f64 = 1000.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewState {
    pub loading: bool,
    pub playing: bool,
    /// How far into the Take's clip the playhead is.
    pub elapsed_ms: i64,
    /// The Backing Track's whole length, which the clip is shown against.
    pub backing_duration_ms: i64,
    pub nudge_ms: i64,
    pub vocal_gain: f64,
    pub backing_gain: f64,
    /// The Take's own, with pitch and the Effects as changed here; tempo never changes.
    pub adjustments: Adjustments,
    /// A Mix-time override of the Take's own; never saved onto it.
    pub backing_source: BackingSource,
    /// Saved back onto the Take, so the next Mix starts from what was heard.
    pub stem_levels: StemLevels,
    pub error: Option<ErrorText>,
    pub save_error: Option<ErrorText>,
    pub deleting: bool,
}

impl ReviewState {
    /// What a Take opens with: its own settings, but a Take fresh from
    /// singing (nudge 0) starts from this device's remembered nudge.
    pub fn opening(take: &Take, remembered_nudge_ms: i64) -> ReviewState {
        ReviewState {
            loading: true,
            playing: false,
            elapsed_ms: 0,
            backing_duration_ms: 0,
            nudge_ms: if take.latency_nudge_ms != 0 { take.latency_nudge_ms } else { remembered_nudge_ms },
            vocal_gain: take.vocal_gain,
            backing_gain: take.backing_gain,
            adjustments: take.adjustments,
            backing_source: take.backing_source,
            stem_levels: take.stem_levels,
            error: None,
            save_error: None,
            deleting: false,
        }
    }

    /// What the engine mixes: the nudge, the gains, and the Effects the Effects Target gives the vocal.
    pub fn vocal_mix(&self) -> VocalMix {
        VocalMix {
            nudge_ms: self.nudge_ms,
            vocal_gain: self.vocal_gain as f32,
            backing_gain: self.backing_gain as f32,
            effects: self.adjustments.vocal_effects(),
        }
    }

    /// What is saved on the Take.
    pub fn update(&self) -> TakeReviewUpdate {
        TakeReviewUpdate {
            latency_nudge_ms: self.nudge_ms,
            vocal_gain: self.vocal_gain,
            backing_gain: self.backing_gain,
            adjustments: self.adjustments,
            stem_levels: Some(self.stem_levels),
        }
    }

    /// A Mix of exactly what is heard now, so it sounds like this playback.
    pub fn mix_request(&self, wav: bool) -> MixRequest {
        MixRequest {
            adjustments: self.adjustments,
            backing_source: self.backing_source,
            stem_levels: self.stem_levels,
            latency_nudge_ms: self.nudge_ms,
            vocal_gain: self.vocal_gain,
            backing_gain: self.backing_gain,
            wav,
        }
    }

    /// Whether the lanes and Play do anything.
    pub fn seekable(&self) -> bool {
        !self.loading && self.error.is_none()
    }
}

/// A typed nudge as applied: whole milliseconds, inside the range.
pub fn applied_nudge(typed: f64) -> i64 {
    (typed.round() as i64).clamp(LATENCY_NUDGE_MS_MIN, LATENCY_NUDGE_MS_MAX)
}

/// The song lane's length: the Backing Track's, never shorter than the stretch the Take covers.
pub fn song_duration_ms(backing_duration_ms: i64, take: &Take) -> i64 {
    backing_duration_ms.max(take.start_position_ms + take.duration_ms).max(1)
}

/// Where the Take's clip sits in the song, as the left edge and width of its marker, in percent.
pub fn take_window(take: &Take, song_ms: i64) -> (f64, f64) {
    let song = song_ms.max(1) as f64;
    (take.start_position_ms as f64 / song * 100.0, take.duration_ms as f64 / song * 100.0)
}

fn lowpass_slider_value(hz: i32) -> f64 {
    let (min, max) = ((LOWPASS_HZ_MIN as f64).ln(), (LOWPASS_HZ_MAX as f64).ln());
    (((hz as f64).ln() - min) / (max - min) * LOWPASS_SLIDER_MAX).round()
}

fn lowpass_from_slider(value: f64) -> i32 {
    let (min, max) = ((LOWPASS_HZ_MIN as f64).ln(), (LOWPASS_HZ_MAX as f64).ln());
    ((min + value / LOWPASS_SLIDER_MAX * (max - min)).exp().round() as i64).clamp(LOWPASS_HZ_MIN, LOWPASS_HZ_MAX) as i32
}

/// Drives the screen: the engine, the state shown, and saving.
#[derive(Clone, Copy, PartialEq)]
struct Review {
    state: Signal<ReviewState>,
    sound: CopyValue<Sound>,
    take: CopyValue<Take>,
    backend: CopyValue<AppBackend>,
    /// Bumped by every change, so only the last in a burst is saved.
    changes: CopyValue<u64>,
    /// A change not saved yet.
    pending: CopyValue<bool>,
    /// Where this device remembers the nudge.
    prefs: Signal<akapela_core::prefs::DevicePrefs>,
}

impl Review {
    fn start_ms(self) -> i64 {
        self.take.peek().start_position_ms
    }

    fn sound(self) -> Sound {
        self.sound.peek().clone()
    }

    /// Fetches and decodes the Backing Track and the vocal, then loads both, at the top of the Take.
    async fn load(mut self, t: Translator) {
        let backend = self.backend.peek().clone();
        let take = self.take.peek().clone();
        let sound = self.sound();
        let loaded = async {
            let backing = crate::player::load_backing(&backend, take.track_id.clone())
                .await
                .map_err(|e| t.describe_error(&e, Some(&t.t("review.loadFailed"))))?;
            let vocal =
                take_vocal(&backend, &take).await.map_err(|e| t.describe_error(&e, Some(&t.t("review.loadFailed"))))?;
            let vocal = akapela_audio::Vocal {
                audio: vocal,
                start_seconds: take.start_position_ms as f64 / 1000.0,
                tempo: take.adjustments.tempo_rate(),
            };
            let prepared = sound.prepare_vocal(vocal).await.map_err(|details| engine_failed(&t, details))?;
            Ok::<_, ErrorText>((backing, prepared))
        }
        .await;
        let (backing, prepared) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                let mut state = self.state.write();
                state.error = Some(error);
                state.loading = false;
                return;
            }
        };
        let backing_duration_ms = (backing.seconds() * 1000.0).round() as i64;
        let adjustments = self.state.peek().adjustments;
        sound.load(backing, adjustments);
        sound.set_vocal_mix(self.state.peek().vocal_mix());
        let loaded = sound.load_vocal(Some(prepared)).and_then(|()| sound.seek(self.start_ms() as f64 / 1000.0));
        let mut state = self.state.write();
        state.backing_duration_ms = backing_duration_ms;
        state.loading = false;
        if let Err(details) = loaded {
            state.error = Some(engine_failed(&t, details));
        }
        drop(state);
        // Saves what is shown, so a remembered nudge the singer never touched is kept too.
        self.schedule_save(t);
    }

    /// Follows the engine: the playhead, and the end of the clip.
    fn follow(mut self, t: &Translator) {
        if self.state.peek().loading || self.state.peek().error.is_some() {
            return;
        }
        let status = self.sound().status();
        if let Some(details) = status.error {
            self.sound().stop();
            let mut state = self.state.write();
            state.error = Some(engine_failed(t, details));
            state.playing = false;
            return;
        }
        let take = self.take.peek().clone();
        let position_ms = (status.position_seconds * 1000.0).round();
        let elapsed_ms =
            take_elapsed_at(take.start_position_ms as f64, position_ms, take.duration_ms as f64).round() as i64;
        let playing = status.playing;
        // The clip has played out: stop, and go back to its top for the next play.
        if playing && position_ms - take.start_position_ms as f64 >= take.duration_ms as f64 {
            self.sound().pause();
            let _ = self.sound().seek(take.start_position_ms as f64 / 1000.0);
            let mut state = self.state.write();
            state.playing = false;
            state.elapsed_ms = 0;
            return;
        }
        let current = self.state.peek();
        if current.playing != playing || current.elapsed_ms != elapsed_ms {
            drop(current);
            let mut state = self.state.write();
            state.playing = playing;
            state.elapsed_ms = elapsed_ms;
        }
    }

    fn toggle(mut self, t: Translator) {
        if !self.state.peek().seekable() {
            return;
        }
        if self.state.peek().playing {
            self.sound().pause();
            self.state.write().playing = false;
            return;
        }
        match self.sound().play() {
            Ok(()) => self.state.write().playing = true,
            Err(details) => self.state.write().error = Some(engine_failed(&t, details)),
        }
    }

    /// Moves within the Take's clip; the Backing Track is the clock both sides run on.
    fn seek(mut self, elapsed_ms: i64, t: Translator) {
        if !self.state.peek().seekable() {
            return;
        }
        let clamped = elapsed_ms.clamp(0, self.take.peek().duration_ms);
        let song_ms = take_song_position(self.start_ms() as f64, clamped as f64);
        self.state.write().elapsed_ms = clamped;
        if let Err(details) = self.sound().seek(song_ms / 1000.0) {
            self.state.write().error = Some(engine_failed(&t, details));
        }
    }

    /// The typed nudge, applied whole and inside its range, and remembered on this device.
    fn set_nudge(mut self, typed: f64, t: Translator) -> i64 {
        let applied = applied_nudge(typed);
        self.state.write().nudge_ms = applied;
        self.sound().set_vocal_mix(self.state.peek().vocal_mix());
        self.prefs.write().latency_nudge_ms = applied;
        self.schedule_save(t);
        applied
    }

    fn set_gains(mut self, vocal: Option<f64>, backing: Option<f64>, t: Translator) {
        {
            let mut state = self.state.write();
            if let Some(vocal) = vocal {
                state.vocal_gain = vocal.clamp(GAIN_MIN, GAIN_MAX);
            }
            if let Some(backing) = backing {
                state.backing_gain = backing.clamp(GAIN_MIN, GAIN_MAX);
            }
        }
        self.sound().set_vocal_mix(self.state.peek().vocal_mix());
        self.schedule_save(t);
    }

    /// Pitch and the Effects; tempo stays the Take's own whatever is passed.
    fn set_adjustments(mut self, next: Adjustments, t: Translator) {
        let adjustments = Adjustments { tempo_percent: self.take.peek().adjustments.tempo_percent, ..next };
        if self.state.peek().adjustments == adjustments {
            return;
        }
        self.state.write().adjustments = adjustments;
        self.sound().adjust(adjustments);
        self.sound().set_vocal_mix(self.state.peek().vocal_mix());
        self.schedule_save(t);
    }

    /// The Backing Source for the next Mix; never saved onto the Take.
    fn set_backing_source(mut self, source: BackingSource) {
        self.state.write().backing_source = source;
    }

    fn schedule_save(mut self, t: Translator) {
        *self.pending.write() = true;
        *self.changes.write() += 1;
        let change = *self.changes.peek();
        spawn(async move {
            crate::timer::sleep(SAVE_DEBOUNCE).await;
            if *self.changes.peek() == change {
                self.flush_save(t);
            }
        });
    }

    /// Saves now whatever is waiting, showing a failure on the screen.
    fn flush_save(self, t: Translator) {
        let Some((backend, take, update)) = self.take_pending() else { return };
        let mut state = self.state;
        spawn(async move {
            let saved = backend.update_take_review(take.track_id, take.id, update).await;
            state.write().save_error = saved.err().map(|error| {
                let reason = t.describe_error(&error, None);
                ErrorText {
                    message: t.with("review.notSaved", &[("reason", reason.message.as_str().into())]),
                    details: reason.details,
                }
            });
        });
    }

    /// Saves whatever is waiting as the screen goes, so leaving never loses a change.
    fn flush_save_on_leaving(self) {
        let Some((backend, take, update)) = self.take_pending() else { return };
        dioxus::core::spawn_forever(async move {
            let _ = backend.update_take_review(take.track_id, take.id, update).await;
        });
    }

    /// What there is to save, if anything, marked as saved.
    fn take_pending(mut self) -> Option<(AppBackend, Take, TakeReviewUpdate)> {
        if !*self.pending.peek() {
            return None;
        }
        *self.pending.write() = false;
        // A debounced save still waiting is this one.
        *self.changes.write() += 1;
        Some((self.backend.peek().clone(), self.take.peek().clone(), self.state.peek().update()))
    }

    /// Deletes the Take after the singer confirmed. Leaves the failure shown when it fails.
    async fn discard(mut self, t: Translator) -> bool {
        if self.state.peek().deleting {
            return false;
        }
        self.state.write().deleting = true;
        self.state.write().error = None;
        let take = self.take.peek().clone();
        let backend = self.backend.peek().clone();
        match backend.delete_take(take.track_id, take.id).await {
            Ok(()) => {
                // Nothing is left to save onto.
                *self.pending.write() = false;
                *self.changes.write() += 1;
                true
            }
            Err(error) => {
                let mut state = self.state.write();
                state.error = Some(t.describe_error(&error, None));
                state.deleting = false;
                false
            }
        }
    }

    /// Lets the engine go: the vocal comes off, and the Backing Track stops.
    fn release(self) {
        self.flush_save_on_leaving();
        let sound = self.sound();
        sound.stop();
        let _ = sound.load_vocal(None);
    }
}

fn engine_failed(t: &Translator, details: String) -> ErrorText {
    ErrorText { message: t.t("player.engineFailed"), details: Some(details) }
}

/// A Take's dry vocal, decoded: by the Library on this device, by the browser's own decoder in the Web App.
async fn take_vocal(backend: &AppBackend, take: &Take) -> akapela_core::Result<akapela_core::Audio> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        backend.take_vocal(take.track_id.clone(), take.id.clone()).await
    }
    #[cfg(target_arch = "wasm32")]
    {
        let AppBackend::Remote(remote) = backend;
        let bytes = remote.take_audio(&take.track_id, &take.id).await?;
        akapela_audio::WebEngine::decode(bytes).await.map_err(akapela_core::Error::unexpected)
    }
}

#[component]
pub fn ReviewScreen(id: TrackId, take_id: TakeId) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let loaded = use_resource({
        let (backend, id) = (backend.clone(), id.clone());
        move || {
            let (backend, id) = (backend.clone(), id.clone());
            async move {
                let track = backend.track(id.clone()).await?;
                let takes = backend.takes(id).await?;
                Ok::<_, akapela_core::Error>((track, takes))
            }
        }
    });
    let found = match &*loaded.read() {
        None => None,
        Some(Ok((track, takes))) => {
            Some(takes.iter().find(|take| take.id == take_id).cloned().map(|take| (track.clone(), take)))
        }
        Some(Err(_)) => Some(None),
    };
    rsx! {
        main { class: "mx-auto max-w-3xl px-6 pb-44 pt-6 sm:pb-12",
            BackToTrack { id: id.clone() }
            if matches!(found, Some(Some(_))) {
                crate::queue::UpNextPrompt { track_id: id.clone(), recorded: true }
            }
            match found {
                None => rsx! {},
                Some(Some((track, take))) => rsx! { ReviewLoaded { key: "{take.id}", track, take } },
                Some(None) => rsx! {
                    section { class: "flex flex-col items-center rounded-[20px] bg-surface px-6 py-16 text-center shadow-[var(--shadow-medium)]",
                        h1 { class: "text-lg font-semibold", {t.t("review.notFound")} }
                        p { class: "mt-2 text-sm text-text-muted", {t.t("track.notFoundBody")} }
                    }
                },
            }
        }
    }
}

#[component]
fn BackToTrack(id: TrackId) -> Element {
    let t = use_t();
    let mut screen = use_context::<Signal<Screen>>();
    rsx! {
        button {
            r#type: "button",
            class: "mb-4 inline-flex h-11 items-center gap-2 rounded-pill pr-4 text-sm font-bold text-text-muted transition hover:text-text",
            onclick: move |_| screen.set(Screen::Track(id.clone())),
            Icon { name: IconName::ArrowLeft, class: "size-4" }
            {t.t("review.back")}
        }
    }
}

#[component]
fn ReviewLoaded(track: Track, take: Take) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = use_player();
    let prefs = use_prefs();
    let mut screen = use_context::<Signal<Screen>>();
    let review = use_hook(|| Review {
        state: Signal::new(ReviewState::opening(&take, prefs.peek().latency_nudge_ms)),
        sound: CopyValue::new(player.lend_sound()),
        take: CopyValue::new(take.clone()),
        backend: CopyValue::new(backend.clone()),
        changes: CopyValue::new(0),
        pending: CopyValue::new(false),
        prefs,
    });
    use_hook(move || {
        spawn(review.load(t));
    });
    use_future(move || async move {
        loop {
            review.follow(&t);
            let every = if review.state.peek().playing { 50 } else { 200 };
            crate::timer::sleep(Duration::from_millis(every)).await;
        }
    });
    use_drop(move || review.release());

    let mut pending_discard = use_signal(|| false);
    let state = review.state.read().clone();
    let track_id = track.id.clone();
    let keep = {
        let id = track_id.clone();
        move |_| {
            review.flush_save_on_leaving();
            screen.set(Screen::Track(id.clone()));
        }
    };
    let confirm_discard = {
        let id = track_id.clone();
        move |_| {
            let id = id.clone();
            spawn(async move {
                if review.discard(t).await {
                    pending_discard.set(false);
                    screen.set(Screen::Track(id));
                }
            });
        }
    };

    rsx! {
        header { class: "mb-6",
            Eyebrow { {t.t("review.eyebrow")} }
            h1 { class: "mt-1 text-3xl font-extrabold tracking-tight", "{track.title}" }
            p { class: "mt-1 text-sm text-text-muted",
                {t.with("review.meta", &[
                    ("date", format_date(take.created_at, &t).into()),
                    ("duration", clock(take.duration_ms).into()),
                    ("start", clock(take.start_position_ms).into()),
                ])}
            }
        }
        PlaybackPanel { review, take: take.clone() }
        VoicePanel { review }
        BackingPanel { review, has_stems: track.separation_state == SeparationState::Ready }
        EffectsPanel { review }
        MixesPanel { review, track_id: track.id.clone(), take_id: take.id.clone() }
        div { class: "flex items-center gap-3",
            button {
                r#type: "button",
                class: "inline-flex h-14 flex-1 items-center justify-center rounded-pill bg-accent px-6 text-sm font-bold text-accent-ink shadow-glow transition hover:brightness-110",
                onclick: keep,
                {t.t("review.keep")}
            }
            button {
                r#type: "button",
                class: "inline-flex h-14 items-center gap-2 rounded-pill bg-surface-mid px-5 text-sm font-bold text-negative transition hover:bg-card",
                onclick: move |_| pending_discard.set(true),
                Icon { name: IconName::Trash2, class: "size-4" }
                {t.t("review.discard")}
            }
        }
        ConfirmDialog {
            open: pending_discard(),
            title: t.t("review.discardTitle"),
            message: t.t("review.discardMessage"),
            confirm_label: t.t("review.discard"),
            busy: state.deleting,
            onconfirm: confirm_discard,
            oncancel: move |_| pending_discard.set(false),
        }
    }
}

/// A slider that reports while it moves and again when let go, like the seek lanes need.
#[component]
fn Lane(
    id: String,
    value: f64,
    min: f64,
    max: f64,
    label: String,
    valuetext: String,
    disabled: bool,
    onscrub: EventHandler<f64>,
    onseek: EventHandler<f64>,
) -> Element {
    rsx! {
        input {
            id: "{id}",
            r#type: "range",
            class: "range-neon h-11 w-full cursor-pointer disabled:cursor-default disabled:opacity-50",
            style: "--range-fill: {range_fill_percent(value, min, max)}",
            min: "{min}",
            max: "{max}",
            step: "100",
            value: "{value}",
            disabled,
            "aria-label": "{label}",
            "aria-valuetext": "{valuetext}",
            oninput: move |event| if let Ok(value) = event.value().parse::<f64>() { onscrub.call(value) },
            onchange: move |event| if let Ok(value) = event.value().parse::<f64>() { onseek.call(value) },
        }
    }
}

/// A labelled slider with its value large beside the label.
#[component]
fn ValueSlider(
    id: String,
    label: String,
    shown: String,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    #[props(default)] slider_label: Option<String>,
    #[props(default)] muted: bool,
    #[props(default)] disabled: bool,
    oninput: EventHandler<f64>,
    #[props(default)] children: Element,
) -> Element {
    let slider_label = slider_label.unwrap_or_else(|| label.clone());
    let tone = if muted { "text-text-muted" } else { "text-text" };
    rsx! {
        div {
            div { class: "mb-1 flex items-baseline justify-between",
                label { r#for: "{id}", class: "text-sm font-bold", "{label}" }
                output { "for": "{id}", class: "text-2xl font-bold tabular-nums {tone}", "{shown}" }
            }
            input {
                id: "{id}",
                r#type: "range",
                class: "range-neon h-12 w-full cursor-pointer disabled:cursor-default disabled:opacity-50",
                style: "--range-fill: {range_fill_percent(value, min, max)}",
                min: "{min}",
                max: "{max}",
                step: "{step}",
                value: "{value}",
                disabled,
                "aria-label": "{slider_label}",
                "aria-valuetext": "{shown}",
                oninput: move |event| if let Ok(value) = event.value().parse::<f64>() { oninput.call(value) },
            }
            {children}
        }
    }
}

/// A row of pill choices, one pressed.
#[component]
fn Segmented(
    label: String,
    options: Vec<(String, String)>,
    selected: String,
    onselect: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "flex items-center gap-1 rounded-pill bg-surface-mid p-1", role: "group", "aria-label": "{label}",
            for (value, text) in options {
                button {
                    key: "{value}",
                    r#type: "button",
                    class: if value == selected { "inline-flex h-9 flex-1 items-center justify-center rounded-pill px-3 text-xs font-bold transition bg-text text-ground" } else { "inline-flex h-9 flex-1 items-center justify-center rounded-pill px-3 text-xs font-bold transition text-text-muted hover:text-text" },
                    "aria-pressed": "{value == selected}",
                    onclick: {
                        let value = value.clone();
                        move |_| onselect.call(value.clone())
                    },
                    "{text}"
                }
            }
        }
    }
}

const PANEL: &str = "mb-4 flex flex-col rounded-[20px] bg-surface p-4 shadow-[var(--shadow-medium)] sm:p-5";

/// Play, the two lanes on their two clocks, and the balance.
#[component]
fn PlaybackPanel(review: Review, take: Take) -> Element {
    let t = use_t();
    let state = review.state.read().clone();
    // A drag in progress outranks the engine's reports until it is let go.
    let mut scrubbing = use_signal(|| None::<i64>);
    let shown_elapsed = scrubbing().unwrap_or(state.elapsed_ms);
    let shown_song = take_song_position(take.start_position_ms as f64, shown_elapsed as f64).round() as i64;
    let song_ms = song_duration_ms(state.backing_duration_ms, &take);
    let (left, width) = take_window(&take, song_ms);
    let seekable = state.seekable();
    let (start_ms, duration_ms) = (take.start_position_ms as f64, take.duration_ms as f64);
    let to_elapsed = move |song: f64| take_elapsed_at(start_ms, song, duration_ms).round() as i64;
    let play_label = if state.playing { t.t("common.pause") } else { t.t("review.playLabel") };
    rsx! {
        section { class: "{PANEL} gap-4", "aria-label": t.t("review.playback"),
            div { class: "flex justify-center",
                button {
                    r#type: "button",
                    class: "flex size-16 shrink-0 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:bg-surface-mid disabled:text-text-muted disabled:shadow-none",
                    disabled: !seekable,
                    "aria-label": "{play_label}",
                    onclick: move |_| review.toggle(t),
                    if state.loading {
                        Icon { name: IconName::LoaderCircle, class: "size-6 animate-spin" }
                    } else if state.playing {
                        Icon { name: IconName::Pause, class: "size-6 fill-current" }
                    } else {
                        Icon { name: IconName::Play, class: "size-6 translate-x-px fill-current" }
                    }
                }
            }
            div {
                div { class: "mb-1 flex items-baseline justify-between gap-2",
                    label { r#for: "review-seek-take", class: "text-sm font-bold", {t.t("review.yourTake")} }
                    span { class: "text-xs tabular-nums text-text-muted", "{clock(shown_elapsed)} / {clock(take.duration_ms)}" }
                }
                Lane {
                    id: "review-seek-take",
                    value: shown_elapsed as f64,
                    min: 0.0,
                    max: take.duration_ms.max(1) as f64,
                    label: t.t("review.seekTake"),
                    valuetext: clock(shown_elapsed),
                    disabled: !seekable,
                    onscrub: move |value: f64| scrubbing.set(Some(value.round() as i64)),
                    onseek: move |value: f64| {
                        scrubbing.set(None);
                        review.seek(value.round() as i64, t);
                    },
                }
            }
            div {
                div { class: "mb-1 flex items-baseline justify-between gap-2",
                    label { r#for: "review-seek-song", class: "text-sm font-bold", {t.t("review.backingTrack")} }
                    span { class: "text-xs tabular-nums text-text-muted", "{clock(shown_song)} / {clock(song_ms)}" }
                }
                Lane {
                    id: "review-seek-song",
                    value: shown_song as f64,
                    min: take.start_position_ms as f64,
                    max: (take.start_position_ms + take.duration_ms) as f64,
                    label: t.t("review.seekSong"),
                    valuetext: clock(shown_song),
                    disabled: !seekable,
                    onscrub: move |value: f64| scrubbing.set(Some(to_elapsed(value))),
                    onseek: move |value: f64| {
                        scrubbing.set(None);
                        review.seek(to_elapsed(value), t);
                    },
                }
                div {
                    class: "relative h-1 overflow-hidden rounded-pill bg-surface-mid",
                    title: t.with("review.windowTitle", &[("length", clock(song_ms).into())]),
                    "aria-hidden": "true",
                    div {
                        class: "absolute inset-y-0 min-w-[3px] rounded-pill bg-accent/40",
                        style: "left: {left}%; width: {width}%",
                    }
                }
                p { class: "mt-1 text-xs text-text-muted",
                    {t.with("review.clocks", &[
                        ("from", clock(take.start_position_ms).into()),
                        ("to", clock(take.start_position_ms + take.duration_ms).into()),
                        ("length", clock(song_ms).into()),
                    ])}
                }
            }
            div { class: "flex flex-col gap-4 border-t border-border/30 pt-4",
                ValueSlider {
                    id: "review-vocal-gain",
                    label: t.t("review.vocalVolume"),
                    shown: format_gain(state.vocal_gain),
                    value: state.vocal_gain,
                    min: GAIN_MIN,
                    max: GAIN_MAX,
                    step: 0.05,
                    oninput: move |value| review.set_gains(Some(value), None, t),
                }
                ValueSlider {
                    id: "review-backing-gain",
                    label: t.t("review.backingVolume"),
                    shown: format_gain(state.backing_gain),
                    value: state.backing_gain,
                    min: GAIN_MIN,
                    max: GAIN_MAX,
                    step: 0.05,
                    oninput: move |value| review.set_gains(None, Some(value), t),
                    if state.backing_source == BackingSource::Stems {
                        p { class: "mt-1 text-xs text-text-muted", {t.t("review.backingVolumeHint")} }
                    }
                }
                p { class: "text-xs text-text-muted", {t.t("review.balance")} }
            }
            ErrorMessage { error: state.error.clone() }
        }
    }
}

/// The latency nudge: typed, and only while paused.
#[component]
fn VoicePanel(review: Review) -> Element {
    let t = use_t();
    let state = review.state.read().clone();
    let mut notice = use_signal(|| None::<String>);
    // Bumped after each commit, so the field shows what was applied even when that did not change.
    let mut field = use_signal(|| 0u64);
    let playing = state.playing;
    use_effect(move || {
        if review.state.read().playing {
            notice.set(None);
            field += 1;
        }
    });
    let unit_tone = if playing { "opacity-50" } else { "" };
    rsx! {
        section { class: "{PANEL} gap-5", "aria-labelledby": "review-voice-heading",
            div {
                h2 { id: "review-voice-heading", class: "text-xs font-bold text-text-muted", {t.t("review.yourVoice")} }
                p { class: "mt-1 text-xs text-text-muted", {t.t("review.yourVoiceBody")} }
            }
            div {
                label { r#for: "review-nudge", class: "mb-1 block text-sm font-bold", {t.t("review.nudge")} }
                div { class: "flex items-center gap-2",
                    input {
                        key: "{field}",
                        id: "review-nudge",
                        r#type: "number",
                        inputmode: "numeric",
                        class: "h-12 w-32 rounded-[6px] border border-border-light bg-surface-mid px-3 text-right text-2xl font-bold tabular-nums text-text outline-none focus:border-text disabled:cursor-default disabled:opacity-50",
                        min: "{LATENCY_NUDGE_MS_MIN}",
                        max: "{LATENCY_NUDGE_MS_MAX}",
                        step: "1",
                        initial_value: "{state.nudge_ms}",
                        disabled: playing,
                        "aria-label": t.t("review.nudgeField"),
                        onchange: move |event| {
                            let text = event.value();
                            // Blank or a lone minus is not a value: the nudge in force stays.
                            match text.trim().parse::<f64>().ok().filter(|typed| typed.is_finite()) {
                                Some(typed) => {
                                    let applied = review.set_nudge(typed, t);
                                    notice.set((applied != typed.round() as i64).then(|| {
                                        t.with("review.nudgeClamped", &[("applied", format_latency_nudge(applied).into())])
                                    }));
                                }
                                None => notice.set(None),
                            }
                            field += 1;
                        },
                    }
                    span { class: "text-sm font-bold text-text-muted {unit_tone}", "ms" }
                }
                p { class: "mt-1 text-xs text-text-muted",
                    {t.with("review.nudgeHint", &[("min", LATENCY_NUDGE_MS_MIN.into()), ("max", LATENCY_NUDGE_MS_MAX.into())])}
                }
                if playing {
                    p { class: "mt-1 text-xs text-text-muted", role: "status", {t.t("review.pauseToChange")} }
                }
                if let Some(notice) = notice() {
                    p { class: "mt-1 text-xs text-warning", role: "status", "{notice}" }
                }
            }
        }
    }
}

/// Backing pitch, the Backing Source for the next Mix, and the locked tempo.
#[component]
fn BackingPanel(review: Review, has_stems: bool) -> Element {
    let t = use_t();
    let state = review.state.read().clone();
    let a = state.adjustments;
    let heard = a.effective_pitch_semitones();
    let sources = [BackingSource::Original, BackingSource::Stems]
        .iter()
        .map(|s| (s.as_str().to_owned(), t.t(&format!("backingSources.{}", s.as_str()))))
        .collect::<Vec<_>>();
    rsx! {
        section { class: "{PANEL} gap-5", "aria-labelledby": "review-backing-heading",
            div {
                h2 { id: "review-backing-heading", class: "text-xs font-bold text-text-muted", {t.t("review.backingTrack")} }
                p { class: "mt-1 text-xs text-text-muted", {t.t("review.backingBody")} }
            }
            ValueSlider {
                id: "review-pitch",
                label: t.t("review.backingPitch"),
                slider_label: t.t("review.backingPitchSlider"),
                shown: format_pitch(heard, t.language),
                value: heard.round(),
                min: PITCH_SEMITONES_MIN as f64,
                max: PITCH_SEMITONES_MAX as f64,
                step: 1.0,
                muted: a.linked,
                disabled: a.linked,
                oninput: move |value: f64| {
                    if !a.linked {
                        let pitch = (value.round() as i64).clamp(PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX) as i32;
                        review.set_adjustments(Adjustments { pitch_semitones: pitch, ..a }, t);
                    }
                },
                if a.linked {
                    p { class: "mt-1 text-xs text-text-muted", {t.t("review.followingTempo")} }
                }
            }
            if has_stems {
                div {
                    div { class: "mb-1 flex items-baseline justify-between",
                        span { class: "text-sm font-bold", {t.t("review.backingSource")} }
                    }
                    Segmented {
                        label: t.t("review.backingSource"),
                        options: sources,
                        selected: state.backing_source.as_str(),
                        onselect: move |value: String| {
                            if let Ok(source) = BackingSource::parse(&value) {
                                review.set_backing_source(source);
                            }
                        },
                    }
                    p { class: "mt-1 text-xs text-text-muted", {t.t("review.backingSourceHint")} }
                }
            }
            div { class: "rounded-[6px] bg-surface-mid px-3 py-2",
                p { class: "text-xs font-bold text-text-muted", {t.t("review.tempo")} }
                p { class: "mt-0.5 text-sm text-text",
                    span { class: "font-bold tabular-nums", "{format_tempo(a.tempo_percent as i64)}" }
                    " "
                    {t.t("review.tempoLocked")}
                }
            }
        }
    }
}

/// The Take's Mixes, and rendering a new one from what is on screen.
#[component]
fn MixesPanel(review: Review, track_id: TrackId, take_id: TakeId) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut mixes = use_resource({
        let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
        move || {
            let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
            async move { backend.mixes(track_id, take_id).await }
        }
    });
    // Keeps progress, completion and failure current while anything renders.
    use_future(move || async move {
        loop {
            crate::timer::sleep(crate::mix_list::MIX_POLL).await;
            let rendering = matches!(&*mixes.peek(), Some(Ok(list)) if list.iter().any(|mix| mix.in_progress()));
            if rendering {
                mixes.restart();
            }
        }
    });
    let mut wav = use_signal(|| false);
    let mut rendering = use_signal(|| false);
    let mut render_error = use_signal(|| None::<ErrorText>);
    let list = match &*mixes.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    let load_error = match &*mixes.read() {
        Some(Err(error)) => Some(t.describe_error(error, None)),
        _ => None,
    };
    let render = {
        let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
        move |_| {
            if rendering() {
                return;
            }
            let request = review.state.peek().mix_request(wav());
            let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
            rendering.set(true);
            render_error.set(None);
            spawn(async move {
                match backend.request_mix(track_id, take_id, request).await {
                    Ok(_) => mixes.restart(),
                    Err(error) => render_error.set(Some(t.describe_error(&error, None))),
                }
                rendering.set(false);
            });
        }
    };

    rsx! {
        section { class: "{PANEL} gap-3", "aria-label": t.t("review.render"),
            div { class: "flex items-center justify-between",
                h2 { class: "text-lg font-extrabold tracking-tight text-text", {t.t("review.mixes")} }
                label { class: "flex items-center gap-2 text-sm text-text-muted",
                    input {
                        r#type: "checkbox",
                        class: "size-4 accent-accent",
                        checked: wav(),
                        onchange: move |event| wav.set(event.checked()),
                    }
                    {t.t("review.alsoWav")}
                }
            }
            button {
                r#type: "button",
                class: "inline-flex h-12 items-center justify-center gap-2 rounded-pill bg-surface-mid px-5 text-sm font-bold text-text transition hover:bg-card disabled:opacity-60",
                disabled: rendering(),
                onclick: render,
                if rendering() {
                    Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                } else {
                    Icon { name: IconName::Disc3, class: "size-4" }
                }
                {t.t("review.renderMix")}
            }
            ErrorMessage { error: render_error() }
            ErrorMessage { error: load_error }
            if !list.is_empty() {
                crate::mix_list::MixList {
                    track_id: track_id.clone(),
                    take_id: take_id.clone(),
                    mixes: list,
                    onchanged: move |_| mixes.restart(),
                }
            }
        }
    }
}

/// Reverb and low-pass, and which side they colour.
#[component]
fn EffectsPanel(review: Review) -> Element {
    let t = use_t();
    let state = review.state.read().clone();
    let a = state.adjustments;
    let targets = EffectsTarget::ALL
        .iter()
        .map(|target| (target.as_str().to_owned(), t.t(&format!("effectsTargets.{}", target.as_str()))))
        .collect::<Vec<_>>();
    let lowpass_shown = format_lowpass_hz(a.lowpass_hz as i64, &t.t("adjustments.lowpassOff"), t.language);
    rsx! {
        section { class: "{PANEL} gap-5", "aria-labelledby": "review-effects-heading",
            div {
                h2 { id: "review-effects-heading", class: "text-xs font-bold text-text-muted", {t.t("review.effects")} }
                p { class: "mt-1 text-xs text-text-muted", {t.t("review.effectsBody")} }
            }
            div {
                p { class: "mb-1 text-sm font-bold", {t.t("review.applyTo")} }
                Segmented {
                    label: t.t("review.effectsTarget"),
                    options: targets,
                    selected: a.effects_target.as_str(),
                    onselect: move |value: String| {
                        if let Some(target) = EffectsTarget::parse(&value) {
                            review.set_adjustments(Adjustments { effects_target: target, ..a }, t);
                        }
                    },
                }
                p { class: "mt-1 text-xs text-text-muted", {t.t("review.effectsDry")} }
            }
            ValueSlider {
                id: "review-reverb",
                label: t.t("adjustments.reverb"),
                slider_label: t.t("adjustments.reverbSlider"),
                shown: format_reverb_amount(a.reverb_amount as i64),
                value: a.reverb_amount as f64,
                min: REVERB_AMOUNT_MIN as f64,
                max: REVERB_AMOUNT_MAX as f64,
                step: 1.0,
                oninput: move |value: f64| {
                    let amount = (value.round() as i64).clamp(REVERB_AMOUNT_MIN, REVERB_AMOUNT_MAX) as i32;
                    review.set_adjustments(Adjustments { reverb_amount: amount, ..a }, t);
                },
            }
            ValueSlider {
                id: "review-lowpass",
                label: t.t("adjustments.lowpass"),
                slider_label: t.t("adjustments.lowpassSlider"),
                shown: lowpass_shown,
                value: lowpass_slider_value(a.lowpass_hz),
                min: 0.0,
                max: LOWPASS_SLIDER_MAX,
                step: 1.0,
                oninput: move |value: f64| review.set_adjustments(Adjustments { lowpass_hz: lowpass_from_slider(value), ..a }, t),
            }
            if let Some(error) = state.save_error.clone() {
                ErrorMessage { error: Some(error) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take() -> Take {
        serde_json::from_value(serde_json::json!({
            "id": "k", "trackId": "t", "startPositionMs": 30_000, "durationMs": 60_000, "filePath": "takes/k.wav",
            "adjustments": { "pitchSemitones": 2, "tempoPercent": 90, "linked": false,
                "reverbAmount": 20, "lowpassHz": 20_000, "effectsTarget": "vocal" },
            "backingSource": "original", "stemLevels": { "guideVocal": 0.0, "instrumental": 1.0 },
            "latencyNudgeMs": 0, "vocalGain": 1.0, "backingGain": 1.0, "createdAt": 1, "updatedAt": 1,
        }))
        .unwrap()
    }

    #[test]
    fn a_fresh_take_starts_from_the_devices_nudge_and_a_kept_one_from_its_own() {
        assert_eq!(ReviewState::opening(&take(), -120).nudge_ms, -120);
        let kept = Take { latency_nudge_ms: 45, ..take() };
        assert_eq!(ReviewState::opening(&kept, -120).nudge_ms, 45);
    }

    #[test]
    fn a_typed_nudge_is_applied_whole_and_inside_its_range() {
        assert_eq!(applied_nudge(12.6), 13);
        assert_eq!(applied_nudge(-9000.0), LATENCY_NUDGE_MS_MIN);
        assert_eq!(applied_nudge(9000.0), LATENCY_NUDGE_MS_MAX);
    }

    #[test]
    fn the_engine_hears_the_vocal_effects_only_where_the_target_aims_them() {
        let state = ReviewState::opening(&take(), 80);
        let mix = state.vocal_mix();
        assert_eq!((mix.nudge_ms, mix.vocal_gain, mix.backing_gain), (80, 1.0, 1.0));
        assert_eq!(mix.effects.reverb_amount, 20);
        let backing = ReviewState {
            adjustments: Adjustments { effects_target: EffectsTarget::Backing, ..take().adjustments },
            ..state
        };
        assert!(backing.vocal_mix().effects.is_neutral());
    }

    #[test]
    fn the_save_carries_everything_shown_but_the_backing_source() {
        let state =
            ReviewState { backing_source: BackingSource::Stems, vocal_gain: 1.4, ..ReviewState::opening(&take(), 0) };
        let update = state.update();
        assert_eq!((update.vocal_gain, update.adjustments), (1.4, take().adjustments));
        assert_eq!(update.stem_levels, Some(take().stem_levels));
    }

    #[test]
    fn the_song_lane_is_never_shorter_than_the_take_and_marks_where_it_sits() {
        assert_eq!(song_duration_ms(0, &take()), 90_000);
        assert_eq!(song_duration_ms(180_000, &take()), 180_000);
        assert_eq!(take_window(&take(), 120_000), (25.0, 50.0));
    }

    #[test]
    fn the_lowpass_slider_runs_log_scaled_end_to_end() {
        assert_eq!(lowpass_slider_value(LOWPASS_HZ_MIN as i32), 0.0);
        assert_eq!(lowpass_from_slider(LOWPASS_SLIDER_MAX), LOWPASS_HZ_MAX as i32);
        assert_eq!(lowpass_from_slider(0.0), LOWPASS_HZ_MIN as i32);
    }
}
