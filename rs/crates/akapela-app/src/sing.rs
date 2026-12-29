//! The Sing screen: the Lyrics fill it, the cover art blurred behind them,
//! with the song's own transport and the record button at the foot. The
//! floating player would only take room from the Lyrics, so it is not drawn
//! here, and nothing interrupts a Take.

use akapela_core::format::{format_duration, format_gain, format_pitch, format_stem_level, format_tempo};
use akapela_core::i18n::{ErrorText, Translator};
use akapela_core::prefs::{VOLUME_MAX, VOLUME_MIN};
use akapela_core::{AppSettings, Backend, BackingSource, ImportState, QueueEntryWithTrack, Track, TrackId};
use dioxus::prelude::*;

use crate::device::{use_prefs, use_t};
use crate::icons::IconName;
use crate::player::{Player, use_player};
use crate::queue::SingerAvatar;
use crate::recorder::{MicPermission, RecordPhase, Recorder, device_label, meter_fraction, use_recorder};
use crate::ui::{ErrorMessage, Icon, range_fill_percent};
use crate::{AppBackend, Screen};

/// The confirmed Song reads better than a file name, but a name the singer
/// typed is the one they chose to see.
pub fn song_label(track: &Track) -> String {
    let typed = || match &track.artist {
        Some(artist) => format!("{artist} · {}", track.title),
        None => track.title.clone(),
    };
    if track.title_edited || track.artist_edited {
        return typed();
    }
    match &track.song {
        Some(song) => format!("{} · {}", song.artist, song.title),
        None => typed(),
    }
}

/// What is being sung over: "Stems" alone with no Guide Vocal in them.
pub fn backing_source_label(track: &Track, t: Translator) -> String {
    match track.backing_source {
        BackingSource::Stems if track.stem_levels.guide_vocal > 0.0 => {
            t.with("stemLevels.summary", &[("level", format_stem_level(track.stem_levels.guide_vocal).as_str().into())])
        }
        source => t.t(&format!("backingSources.{}", source.as_str())),
    }
}

#[component]
pub fn SingScreen(id: TrackId) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let player = use_player();
    // Sung from the Queue: the singer's name shows beside the title, and the
    // entry is used up when this visit ends. Either way, how the visit ended
    // is what decides where Up next is offered.
    let recorded = use_signal(|| false);
    let turn = crate::queue::use_queue_turn(id.clone(), recorded);
    let track = use_resource({
        let (backend, id) = (backend.clone(), id.clone());
        move || {
            let (backend, id) = (backend.clone(), id.clone());
            async move { backend.track_with_job(id).await }
        }
    });
    // What a new recording session starts with. Unreachable, it starts as a
    // fresh Akapela would; the singer can still switch either for this visit.
    let defaults = use_resource({
        let backend = backend.clone();
        move || {
            let backend = backend.clone();
            async move { backend.settings().await.unwrap_or_default() }
        }
    });

    // Ready: the player takes it, keeping it if it already had it playing.
    use_effect({
        let backend = backend.clone();
        move || {
            if let Some(Ok(loaded)) = &*track.read()
                && loaded.track.import_state == ImportState::Ready
            {
                player.open(&backend, &loaded.track, t);
            }
        }
    });

    let defaults = defaults.read().clone();
    let loaded = match &*track.read() {
        None => None,
        Some(Ok(loaded)) => Some(Ok(loaded.track.clone())),
        Some(Err(error)) => Some(Err(error.clone())),
    };
    rsx! {
        main { class: "fixed inset-0 z-30 flex flex-col overflow-hidden bg-ground",
            match loaded {
                None => rsx! {},
                Some(Ok(track)) => match defaults {
                    None => rsx! {},
                    Some(defaults) => rsx! { SingLoaded { track, turn: turn.clone(), recorded, defaults } },
                },
                Some(Err(error)) => rsx! { SingMissing { id: id.clone(), error: t.describe_error(&error, None) } },
            }
        }
    }
}

#[component]
fn BackButton(id: TrackId) -> Element {
    let t = use_t();
    let mut screen = use_context::<Signal<Screen>>();
    rsx! {
        button {
            r#type: "button",
            class: "flex size-11 shrink-0 items-center justify-center rounded-full bg-card/70 text-text backdrop-blur transition hover:bg-card",
            "aria-label": t.t("sing.back"),
            title: t.t("sing.back"),
            onclick: move |_| screen.set(Screen::Track(id.clone())),
            Icon { name: IconName::ChevronDown, class: "size-6" }
        }
    }
}

/// The Track is gone, or never was.
#[component]
fn SingMissing(id: TrackId, error: ErrorText) -> Element {
    let t = use_t();
    let mut screen = use_context::<Signal<Screen>>();
    rsx! {
        header { class: "relative z-10 flex items-center gap-3 px-4 pt-4 sm:gap-4 sm:px-6 sm:pt-6",
            BackButton { id: id.clone() }
        }
        div { class: "flex flex-1 flex-col items-center justify-center px-6 text-center",
            h1 { class: "text-3xl font-black tracking-tight", {t.t("track.notFound")} }
            p { class: "mt-2 max-w-sm text-sm text-text-muted", {t.t("track.notFoundBody")} }
            div { class: "mt-3 max-w-sm", ErrorMessage { error: Some(error) } }
            button {
                r#type: "button",
                class: "mt-6 inline-flex h-12 items-center rounded-pill bg-card px-6 text-sm font-bold text-text transition hover:bg-card-alt",
                onclick: move |_| screen.set(Screen::Library(String::new())),
                {t.t("nav.library")}
            }
        }
    }
}

#[component]
fn SingLoaded(
    track: Track,
    turn: Option<QueueEntryWithTrack>,
    recorded: Signal<bool>,
    defaults: AppSettings,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = use_player();
    #[cfg(not(target_arch = "wasm32"))]
    let prefs = use_prefs();
    let mut screen = use_context::<Signal<Screen>>();
    let recorder = use_recorder(defaults.mic_processing_default, defaults.monitoring_default);
    #[cfg(not(target_arch = "wasm32"))]
    use_hook(move || recorder.prepare(prefs));
    // A saved Take lands on its Review screen rather than staying here.
    use_effect({
        let id = track.id.clone();
        move || {
            if let Some(take) = recorder.state.read().saved_take.clone() {
                let mut recorded = recorded;
                recorded.set(true);
                screen.set(Screen::Review(id.clone(), take.id));
            }
        }
    });
    // The position shown while the thumb is dragged, before the seek is committed.
    let mut scrubbing = use_signal(|| None::<i64>);

    let words = use_resource({
        let (backend, id) = (backend.clone(), track.id.clone());
        move || {
            let (backend, id) = (backend.clone(), id.clone());
            async move { backend.lyrics(id).await }
        }
    });
    let lyrics = words.read().as_ref().and_then(|answer| answer.as_ref().ok()).cloned().flatten();
    let offset = use_lyrics_offset(&track);

    let state = player.state.read().clone();
    let current = state.holds(&track.id);
    let position = if current { state.position_ms } else { 0 };
    let duration = track.duration_ms.unwrap_or(0).max(if current { state.duration_ms } else { 0 });
    let adjustments = if current { state.adjustments } else { track.adjustments };
    let shown = scrubbing().unwrap_or(position);
    let max = duration.max(1);
    let ready = track.import_state == ImportState::Ready;
    let transport = recorder.state.read().transport_available();
    let details = format!(
        "{} · {} · {}",
        format_pitch(adjustments.effective_pitch_semitones(), t.language),
        format_tempo(adjustments.tempo_percent as i64),
        backing_source_label(&track, t)
    );
    let cover = backend.cover_url(&track);
    // Who sings after this, so the room can see it coming: the first entry
    // in the Queue that is not the one being sung now.
    let queue = crate::queue::use_queue();
    let next = queue.entries.read().iter().find(|entry| Some(&entry.id) != turn.as_ref().map(|turn| &turn.id)).cloned();
    let singer = turn.as_ref().and_then(|turn| turn.singer_name.clone());
    let open_id = track.id.clone();
    let no_words = match &track.song {
        Some(song) => t.with(
            "sing.noWords",
            &[
                ("provider", t.t(&format!("lyricsProviders.{}", track.lyrics_provider.as_str())).as_str().into()),
                ("song", format!("{} · {}", song.artist, song.title).as_str().into()),
            ],
        ),
        None => t.t("sing.noSong"),
    };

    rsx! {
        // The cover art is the only colour on the page.
        div { class: "pointer-events-none absolute inset-0", "aria-hidden": "true",
            img { src: "{cover}", alt: "", class: "size-full scale-125 object-cover opacity-45 blur-3xl" }
            div { class: "absolute inset-0 bg-gradient-to-b from-ground/55 via-ground/75 to-ground" }
        }

        header { class: "relative z-10 flex items-center gap-3 px-4 pt-4 sm:gap-4 sm:px-6 sm:pt-6",
            BackButton { id: track.id.clone() }
            if singer.is_some() {
                SingerAvatar { name: singer.clone(), size: 44, class: "hidden sm:flex" }
            }
            div { class: "min-w-0 flex-1",
                if let Some(name) = &singer {
                    p { class: "truncate text-lg font-black tracking-tight text-text sm:text-2xl",
                        {t.with("sing.isSinging", &[("name", name.as_str().into())])}
                    }
                    p { class: "truncate text-xs text-text-muted sm:text-sm", "{song_label(&track)} · {details}" }
                } else {
                    p { class: "truncate text-lg font-black tracking-tight text-text sm:text-2xl", {song_label(&track)} }
                    p { class: "truncate text-xs text-text-muted sm:text-sm", "{details}" }
                }
            }
            if let Some(next) = next {
                p { class: "hidden max-w-xs shrink-0 items-center gap-2.5 rounded-pill bg-card/70 py-1.5 pl-1.5 pr-4 text-sm backdrop-blur md:flex",
                    SingerAvatar { name: next.singer_name.clone(), size: 30 }
                    span { class: "min-w-0 truncate",
                        span { class: "text-text-muted", {t.t("sing.next")} }
                        b { class: "font-extrabold", {next.singer_name.clone().unwrap_or_else(|| next.track.title.clone())} }
                        if next.singer_name.is_some() {
                            span { class: "text-text-muted", " · {next.track.title}" }
                        }
                    }
                }
            }
        }

        div { class: "relative z-10 min-h-0 flex-1",
            if let Some(lyrics) = lyrics.clone() {
                crate::lyrics_view::LyricsView {
                    lyrics,
                    position_ms: position,
                    duration_ms: duration,
                    offset_ms: (offset.shown)(),
                    onseek: move |at: i64| player.seek(at, t),
                }
            } else {
            div { class: "flex h-full flex-col items-center justify-center px-6 text-center",
                h1 { class: "text-3xl font-black tracking-tight", {t.t("sing.noLyrics")} }
                p { class: "mt-2 max-w-sm text-sm text-text-muted", "{no_words}" }
                button {
                    r#type: "button",
                    class: "mt-6 inline-flex h-12 items-center rounded-pill bg-card px-6 text-sm font-bold text-text transition hover:bg-card-alt",
                    onclick: move |_| screen.set(Screen::Track(open_id.clone())),
                    {t.t("sing.openTrack")}
                }
            }
            }
        }

        footer {
            class: "relative z-10 flex flex-col items-center gap-3 px-4 pt-3 sm:px-6",
            style: "padding-bottom: calc(max(0.5rem, env(safe-area-inset-bottom)) + 1.25rem)",
            if ready && transport {
                div { class: "flex w-full max-w-3xl items-center gap-3",
                    PlayButton { player, current, busy: !matches!(recorder.state.read().phase, RecordPhase::Idle | RecordPhase::Done | RecordPhase::Error) }
                    span { class: "w-10 text-right text-xs tabular-nums text-text-muted sm:w-12", {format_duration(Some(shown))} }
                    input {
                        r#type: "range",
                        class: "range-neon h-10 min-w-0 flex-1 cursor-pointer disabled:cursor-default",
                        style: "--range-fill: {range_fill_percent(shown as f64, 0.0, max as f64)}",
                        min: "0",
                        max: "{max}",
                        step: "100",
                        value: "{shown}",
                        disabled: !current || !state.seekable(),
                        "aria-label": t.t("audioPlayer.seek"),
                        oninput: move |event| scrubbing.set(event.value().parse::<f64>().ok().map(|v| v as i64)),
                        onchange: move |event| {
                            scrubbing.set(None);
                            if let Ok(value) = event.value().parse::<f64>() {
                                player.seek(value as i64, t);
                            }
                        },
                    }
                    span { class: "w-12 text-xs tabular-nums text-text-muted", "-{format_duration(Some((duration - shown).max(0)))}" }
                    VolumeControl { player }
                }
            }
            if current {
                ErrorMessage { error: state.error.clone() }
            }
            if let Some(reason) = (offset.save_error)() {
                ErrorMessage { error: Some(ErrorText { message: t.with("sing.offsetNotSaved", &[("reason", reason.message.as_str().into())]), details: reason.details }) }
            }
            // On a phone the offset gets its own row; beside the record button there is no room.
            if lyrics.is_some() && transport {
                div { class: "sm:hidden",
                    crate::lyrics_view::LyricsOffsetControl { offset_ms: (offset.shown)(), onchange: { let offset = offset.clone(); move |next| offset.set(next) } }
                }
            }
            if ready {
                RecordControl { recorder, track: track.clone(),
                    left: rsx! {},
                    right: rsx! {
                        if lyrics.is_some() && transport {
                            div { class: "hidden sm:block",
                                crate::lyrics_view::LyricsOffsetControl { offset_ms: (offset.shown)(), onchange: { let offset = offset.clone(); move |next| offset.set(next) } }
                            }
                        }
                    },
                }
            }
        }
    }
}

/// How long the Lyrics Offset waits for the nudging to stop before it is saved.
const OFFSET_SAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);

/// The Lyrics Offset on the Sing screen: it moves under the singer's thumb
/// and is saved once the nudging stops, so a run of taps is one request. A
/// nudge made just before leaving the screen is saved on the way out.
#[derive(Clone)]
struct LyricsOffset {
    shown: Signal<i64>,
    /// The nudge waiting to be saved, with its generation; not a signal, so
    /// leaving the screen can still read it.
    pending: std::rc::Rc<std::cell::Cell<Option<(u32, i64)>>>,
    save_error: Signal<Option<ErrorText>>,
    track: TrackId,
    backend: AppBackend,
    t: Translator,
}

impl LyricsOffset {
    fn set(&self, next: i64) {
        let mut shown = self.shown;
        shown.set(next);
        let generation = self.pending.get().map_or(0, |(generation, _)| generation) + 1;
        self.pending.set(Some((generation, next)));
        let this = self.clone();
        spawn(async move {
            crate::timer::sleep(OFFSET_SAVE_DEBOUNCE).await;
            if this.pending.get().is_some_and(|(pending, _)| pending == generation) {
                this.flush();
            }
        });
    }

    /// Saves the waiting nudge now, on a task that outlives the screen.
    fn flush(&self) {
        let Some((_, offset_ms)) = self.pending.take() else { return };
        let (backend, id, t, mut save_error) = (self.backend.clone(), self.track.clone(), self.t, self.save_error);
        dioxus::core::spawn_forever(async move {
            let shown = match backend.save_lyrics_offset(id, offset_ms).await {
                Ok(_) => None,
                Err(error) => Some(t.describe_error(&error, None)),
            };
            if let Ok(mut error) = save_error.try_write() {
                *error = shown;
            }
        });
    }
}

fn use_lyrics_offset(track: &Track) -> LyricsOffset {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let shown = use_signal(|| track.lyrics_offset_ms);
    let save_error = use_signal(|| None);
    let track = track.id.clone();
    let offset = use_hook(move || LyricsOffset { shown, pending: Default::default(), save_error, track, backend, t });
    use_drop({
        let offset = offset.clone();
        move || offset.flush()
    });
    offset
}

/// The volume slider, at the end of the progress bar.
#[component]
fn VolumeControl(player: Player) -> Element {
    let t = use_t();
    let prefs = use_prefs();
    let volume = prefs.read().volume;
    rsx! {
        div { class: "hidden items-center gap-2 sm:flex",
            Icon {
                name: if volume <= VOLUME_MIN { IconName::VolumeX } else { IconName::Volume2 },
                class: "size-4 shrink-0 text-text-muted",
            }
            input {
                r#type: "range",
                class: "range-neon h-10 w-24 cursor-pointer",
                style: "--range-fill: {range_fill_percent(volume, VOLUME_MIN, VOLUME_MAX)}",
                min: "{VOLUME_MIN}",
                max: "{VOLUME_MAX}",
                step: "0.01",
                value: "{volume}",
                "aria-label": t.t("playerBar.volume"),
                "aria-valuetext": format_gain(volume),
                oninput: move |event| {
                    if let Ok(value) = event.value().parse::<f64>() {
                        player.set_volume(prefs, value);
                    }
                },
            }
        }
    }
}

/// Play and pause, at the start of the progress bar it moves. Waits while a Take is recorded.
#[component]
fn PlayButton(player: Player, current: bool, busy: bool) -> Element {
    let t = use_t();
    let state = player.state.read().clone();
    rsx! {
        button {
            r#type: "button",
            class: "flex size-11 shrink-0 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:bg-card disabled:text-text-muted disabled:shadow-none",
            // While a Take is counted in or recorded the recording drives playback.
            disabled: !current || busy || state.error.is_some(),
            "aria-label": if state.playing { t.t("common.pause") } else { t.t("common.play") },
            onclick: move |_| player.toggle(t),
            if state.loading {
                Icon { name: IconName::LoaderCircle, class: "size-5 animate-spin" }
            } else if state.playing {
                Icon { name: IconName::Pause, class: "size-5 fill-current" }
            } else {
                Icon { name: IconName::Play, class: "size-5 translate-x-px fill-current" }
            }
        }
    }
}

/// Three columns with the middle one at the centre of the screen whatever
/// the sides hold: the record button, with the Lyrics Offset to its right.
#[component]
fn Centered(left: Element, center: Element, right: Element) -> Element {
    rsx! {
        div { class: "grid w-full grid-cols-[1fr_auto_1fr] items-center gap-4 sm:gap-8",
            div { class: "flex justify-end", {left} }
            {center}
            div { class: "flex justify-start", {right} }
        }
    }
}

/// A pill toggle for the microphone's choices.
#[component]
pub(crate) fn ChoiceToggle(on: bool, icon: IconName, label: String, onclick: EventHandler<MouseEvent>) -> Element {
    let look =
        if on { "bg-accent text-accent-ink hover:brightness-110" } else { "bg-card text-text-muted hover:text-text" };
    rsx! {
        button {
            r#type: "button",
            class: "inline-flex h-9 items-center gap-1.5 rounded-pill px-4 text-xs font-bold transition {look}",
            "aria-pressed": "{on}",
            onclick: move |event| onclick.call(event),
            Icon { name: icon, class: "size-3.5" }
            "{label}"
        }
    }
}

/// The record button, the centrepiece of the controls: ringed by the
/// microphone's level while a Take records, with `left` and `right` beside it.
#[component]
fn RecordControl(recorder: Recorder, track: Track, left: Element, right: Element) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = use_player();
    let prefs = use_prefs();
    let state = recorder.state.read().clone();
    let input = player.input.read().clone();
    let small_button =
        "inline-flex h-10 items-center rounded-pill px-5 text-xs font-bold text-text-muted transition hover:text-text";

    // Natively the engine opened the microphone; it says when there is none.
    if let Some(details) = input.error.clone().filter(|_| !cfg!(target_arch = "wasm32")) {
        return rsx! {
            div { class: "flex w-full max-w-3xl flex-col items-center gap-3",
                Centered { left, center: rsx! {}, right }
                ErrorMessage { error: Some(ErrorText { message: t.t("record.noMic"), details: Some(details) }) }
            }
        };
    }

    if state.permission != MicPermission::Granted {
        let requesting = state.permission == MicPermission::Requesting;
        return rsx! {
            div { class: "flex w-full max-w-3xl flex-col items-center gap-3",
                Centered { left, right, center: rsx! {
                    button {
                        r#type: "button",
                        class: "inline-flex h-14 items-center gap-2 rounded-pill bg-card px-6 text-sm font-bold text-text transition hover:bg-card-alt disabled:opacity-60",
                        disabled: requesting,
                        onclick: move |_| {
                            #[cfg(target_arch = "wasm32")]
                            recorder.enable_microphone(prefs, t);
                        },
                        if requesting {
                            Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                        } else {
                            Icon { name: IconName::Mic, class: "size-4" }
                        }
                        {t.t("record.enable")}
                    }
                } }
                if state.permission == MicPermission::Denied {
                    div { class: "flex flex-col items-center gap-1 text-center",
                        div { class: "max-w-xs",
                            ErrorMessage { error: state.error.clone().or(Some(ErrorText { message: t.t("record.micRefused"), details: None })) }
                        }
                        p { class: "max-w-xs text-xs text-text-muted", {t.t("record.allowHint")} }
                    }
                }
            }
        };
    }

    let fraction = meter_fraction(input.peak, input.rms);
    let degrees = (fraction * 360.0).round();
    let ring = format!(
        "background: conic-gradient(var(--color-rec) {degrees}deg, color-mix(in srgb, var(--color-rec) 22%, transparent) {degrees}deg)"
    );
    let selected = state.selected.clone().unwrap_or_else(|| input.device.clone());

    rsx! {
        div { class: "flex w-full max-w-3xl flex-col items-center gap-3",
            match state.phase {
                RecordPhase::Idle => rsx! {
                    div { class: "flex w-full flex-wrap items-center justify-center gap-2",
                        if state.devices.len() > 1 {
                            select {
                                class: "h-9 max-w-52 truncate rounded-pill bg-card px-4 text-xs font-bold text-text focus:outline-none",
                                "aria-label": t.t("record.microphone"),
                                onchange: move |event| recorder.select_device(event.value(), prefs, t),
                                for (index, device) in state.devices.iter().enumerate() {
                                    option {
                                        key: "{device.id}",
                                        value: "{device.id}",
                                        selected: device.id == selected,
                                        {device_label(device, index, t)}
                                    }
                                }
                            }
                        }
                        // The browser's voice processing; a native microphone has none to turn on.
                        if cfg!(target_arch = "wasm32") {
                            ChoiceToggle {
                                on: state.processing,
                                icon: IconName::Settings2,
                                label: if state.processing { t.t("record.processingOn") } else { t.t("record.processingOff") },
                                onclick: move |_| {
                                    #[cfg(target_arch = "wasm32")]
                                    recorder.set_processing(!recorder.state.peek().processing, t);
                                },
                            }
                        }
                        if input.can_monitor || cfg!(target_arch = "wasm32") {
                            ChoiceToggle {
                                on: state.monitoring,
                                icon: IconName::Headphones,
                                label: if state.monitoring { t.t("record.monitoringOn") } else { t.t("record.monitoringOff") },
                                onclick: move |_| recorder.set_monitoring(!recorder.state.peek().monitoring),
                            }
                        }
                    }
                    Centered { left, right, center: rsx! {
                        button {
                            r#type: "button",
                            class: "flex size-20 shrink-0 items-center justify-center rounded-full bg-rec text-white shadow-[0_0_36px_color-mix(in_srgb,var(--color-rec)_55%,transparent)] ring-4 ring-rec/25 transition hover:brightness-110 sm:size-24",
                            "aria-label": t.t("record.record"),
                            title: t.t("record.record"),
                            onclick: move |_| recorder.start(&track, t),
                            span { class: "size-7 rounded-full bg-white sm:size-8" }
                        }
                    } }
                    ErrorMessage { error: state.error.clone() }
                },
                RecordPhase::CountingDown => rsx! {
                    div { class: "flex flex-col items-center gap-2",
                        p { class: "flex size-20 items-center justify-center rounded-full border-4 border-rec text-5xl font-black tabular-nums text-text sm:size-24",
                            "{state.countdown}"
                        }
                        button { r#type: "button", class: small_button, onclick: move |_| recorder.cancel_countdown(),
                            {t.t("common.cancel")}
                        }
                    }
                },
                RecordPhase::Recording => rsx! {
                    div { class: "flex flex-col items-center gap-2",
                        p { class: "flex items-center gap-2 text-xs font-extrabold text-rec",
                            span { class: "size-2 animate-pulse rounded-full bg-rec", "aria-hidden": "true" }
                            {t.t("record.recording")}
                        }
                        div {
                            class: "flex size-24 items-center justify-center rounded-full p-1.5 transition-[background] duration-75 sm:size-28",
                            style: "{ring}",
                            role: "meter",
                            "aria-label": t.t("record.level"),
                            "aria-valuenow": "{(fraction * 100.0).round()}",
                            "aria-valuemin": "0",
                            "aria-valuemax": "100",
                            button {
                                r#type: "button",
                                class: "flex size-full items-center justify-center rounded-full bg-rec text-white shadow-[0_0_36px_color-mix(in_srgb,var(--color-rec)_55%,transparent)] transition hover:brightness-110",
                                "aria-label": t.t("record.stop"),
                                title: t.t("record.stop"),
                                onclick: {
                                    let backend = backend.clone();
                                    move |_| recorder.stop(backend.clone(), t)
                                },
                                Icon { name: IconName::Square, class: "size-7 fill-current" }
                            }
                        }
                        // Throws the Take away on the spot. Small and below Stop, so it is not hit instead.
                        button { r#type: "button", class: small_button, title: t.t("record.cancelHint"),
                            onclick: move |_| recorder.cancel(t),
                            {t.t("record.cancel")}
                        }
                    }
                },
                RecordPhase::Encoding | RecordPhase::Uploading => rsx! {
                    div { class: "flex w-full max-w-xs flex-col items-center gap-2",
                        p { class: "flex items-center gap-2 text-sm font-bold text-text",
                            Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                            if state.phase == RecordPhase::Encoding { {t.t("record.preparing")} } else { {t.t("record.saving")} }
                        }
                        if state.phase == RecordPhase::Uploading {
                            // How far the save has got is not reported; this says it is under way.
                            div { class: "h-1.5 w-full overflow-hidden rounded-pill bg-card", role: "progressbar",
                                div { class: "h-full w-1/3 animate-pulse rounded-pill bg-neon" }
                            }
                        }
                    }
                },
                RecordPhase::Done => rsx! {
                    div { class: "flex items-center gap-3 rounded-pill bg-card py-2 pl-4 pr-2",
                        Icon { name: IconName::CircleCheck, class: "size-4 shrink-0 text-accent-text" }
                        p { class: "text-sm font-bold text-text", {t.t("record.saved")} }
                        button {
                            r#type: "button",
                            class: "flex size-8 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:text-text",
                            "aria-label": t.t("record.another"),
                            onclick: move |_| recorder.dismiss(),
                            Icon { name: IconName::X, class: "size-4" }
                        }
                    }
                },
                RecordPhase::Error => rsx! {
                    div { class: "flex flex-col items-center gap-2 text-center",
                        div { class: "flex items-start gap-2 text-left",
                            Icon { name: IconName::CircleAlert, class: "mt-0.5 size-4 shrink-0 text-negative" }
                            ErrorMessage { error: state.error.clone() }
                        }
                        div { class: "flex items-center gap-2",
                            button {
                                r#type: "button",
                                class: "inline-flex h-10 items-center gap-1.5 rounded-pill bg-card px-5 text-xs font-bold text-text transition hover:bg-card-alt",
                                onclick: {
                                    let backend = backend.clone();
                                    move |_| recorder.retry(backend.clone(), t)
                                },
                                Icon { name: IconName::RotateCcw, class: "size-3.5" }
                                {t.t("common.retry")}
                            }
                            button {
                                r#type: "button",
                                class: "inline-flex h-10 items-center rounded-pill px-4 text-xs font-bold text-text-muted transition hover:text-text",
                                onclick: move |_| recorder.dismiss(),
                                {t.t("record.discard")}
                            }
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akapela_core::i18n::Language;
    use akapela_core::{SongProviderIds, StemLevels, TrackSong};

    fn track() -> Track {
        serde_json::from_value(serde_json::json!({
            "id": "t", "title": "yesterday (remastered)", "artist": null, "durationMs": 1000, "coverPath": null,
            "sourceKind": "upload", "sourceRef": "yesterday.mp3", "importState": "ready",
            "separationState": "none", "backingSource": "original", "stemLevels": { "guideVocal": 0, "instrumental": 1 },
            "stemsModel": null, "adjustments": { "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 20000, "effectsTarget": "backing" },
            "song": null, "lyricsProvider": "lrclib", "lyricsOffsetMs": 0, "titleEdited": false, "artistEdited": false,
            "coverEdited": false, "createdAt": 0, "updatedAt": 0
        }))
        .unwrap()
    }

    #[test]
    fn the_confirmed_song_names_the_screen_unless_the_singer_typed_a_name() {
        let mut track = track();
        assert_eq!(song_label(&track), "yesterday (remastered)");
        track.song = Some(TrackSong {
            artist: "The Beatles".into(),
            title: "Yesterday".into(),
            provider_ids: SongProviderIds::default(),
            album_art_url: None,
        });
        assert_eq!(song_label(&track), "The Beatles · Yesterday");
        track.title_edited = true;
        track.artist = Some("Me".into());
        assert_eq!(song_label(&track), "Me · yesterday (remastered)");
    }

    #[test]
    fn stems_say_how_much_guide_vocal_is_in_them() {
        let t = Translator::new(Language::En);
        let mut track = track();
        assert_eq!(backing_source_label(&track, t), "Original");
        track.backing_source = BackingSource::Stems;
        assert_eq!(backing_source_label(&track, t), "Stems");
        track.stem_levels = StemLevels { guide_vocal: 0.3, instrumental: 1.0 };
        assert_eq!(backing_source_label(&track, t), format!("Stems · Guide Vocal {}", format_stem_level(0.3)));
    }
}
