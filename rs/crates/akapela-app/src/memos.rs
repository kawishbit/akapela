//! Memos (#101): a list beside an editor, as in direction A. The editor has
//! C's preset chips and per-group switches, and recording uses B's big clock.
//! On a phone the editor and the recorder open as a sheet over the list.
//!
//! A Memo is kept as it was sung. Its trim and Memo Sound only change how it
//! plays here and how it exports.

use std::sync::Arc;
use std::time::Duration;

use akapela_core::format::{format_lowpass_hz, format_pitch, format_reverb_amount};
use akapela_core::i18n::{ErrorText, Translator};
use akapela_core::{
    AppSettings, Audio, AudioFormat, Backend, EQ_RANGE_DB, HIGHPASS_MAX_HZ, HIGHPASS_MIN_HZ, JobState, LOWPASS_MAX_HZ,
    LOWPASS_MIN_HZ, Memo, MemoMeta, MemoPreset, MemoPresetCreate, MemoSound, MemoUpdate, MemoWithJob, PITCH_RANGE,
    REVERB_MAX, memo_matches,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::clock;
use crate::dates::{format_date, format_short_date, now_ms};
use crate::device::{use_prefs, use_t};
use crate::icons::IconName;
use crate::player::{Sound, use_player};
use crate::recorder::{MicPermission, RecordPhase, device_label, meter_fraction, use_recorder};
use crate::sing::ChoiceToggle;
use crate::ui::{Chip, ConfirmDialog, ErrorMessage, Icon, NeonRange, Panel, PrimaryButton, SecondaryButton};

/// How long after the last move of a handle or slider the Memo is saved.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
/// The shortest a trim can leave a Memo.
const MIN_TRIM_MS: i64 = 100;
/// How many bars the waveform is drawn with.
const WAVEFORM_BARS: usize = 120;
/// How far ‹‹ and ›› move.
const SKIP_MS: i64 = 5_000;
/// How often the list is read again while nothing here changes it, for
/// Memos made on another device.
const IDLE_REFRESH: Duration = Duration::from_secs(15);

/// The loudest sample in each of `bars` stretches of the audio, 0..=1, scaled
/// so the loudest bar fills the height.
pub fn waveform(audio: &Audio, bars: usize) -> Vec<f32> {
    let frames = audio.frames();
    let channels = audio.channels.max(1);
    if frames == 0 || bars == 0 {
        return vec![0.0; bars];
    }
    let mut peaks: Vec<f32> = (0..bars)
        .map(|bar| {
            let (from, to) =
                (frames * bar / bars, (frames * (bar + 1) / bars).max(frames * bar / bars + 1).min(frames));
            audio.samples[from * channels..to * channels].iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
        })
        .collect();
    let loudest = peaks.iter().copied().fold(0.0f32, f32::max);
    if loudest > 0.0 {
        for peak in &mut peaks {
            *peak /= loudest;
        }
    }
    peaks
}

/// What a preset is called: a built-in one in the singer's Language.
pub fn preset_name(preset: &MemoPreset, t: Translator) -> String {
    if !preset.built_in {
        return preset.name.clone();
    }
    match preset.id.as_str() {
        "memo-preset-warm" => t.t("memos.presets.warm"),
        "memo-preset-bright" => t.t("memos.presets.bright"),
        "memo-preset-telephone" => t.t("memos.presets.telephone"),
        "memo-preset-hall" => t.t("memos.presets.hall"),
        _ => preset.name.clone(),
    }
}

/// The trim a pair of handles asks for, kept inside the Memo and apart by
/// the shortest trim. `moved_start` says which handle moved, so the other stays.
pub fn clamp_trim(start: i64, end: i64, duration: i64, moved_start: bool) -> (i64, i64) {
    let gap = MIN_TRIM_MS.min(duration);
    let (start, end) = (start.clamp(0, duration), end.clamp(0, duration));
    if moved_start { (start.min(end - gap).max(0), end) } else { (start, end.max(start + gap).min(duration)) }
}

/// The change that saves a trim and a Memo Sound; an end at the end of the
/// recording is saved as none, so it follows the recording.
pub fn shape_update(memo: &Memo) -> MemoUpdate {
    let end = memo.trim_end();
    MemoUpdate {
        trim_start_ms: Some(memo.trim_start_ms),
        trim_end_ms: Some((end < memo.duration_ms).then_some(end)),
        sound: Some(memo.sound),
        ..MemoUpdate::default()
    }
}

fn exporting(memo: &MemoWithJob) -> bool {
    memo.job.as_ref().is_some_and(|job| !job.state.is_finished())
}

fn signed_db(db: i32) -> String {
    if db > 0 { format!("+{db} dB") } else { format!("{db} dB") }
}

/// A Memo's recording, decoded: on this device by the Library, in a browser
/// by the browser's own decoder.
async fn load_memo_audio(backend: &AppBackend, id: String) -> akapela_core::Result<Audio> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        backend.memo_audio(id).await
    }
    #[cfg(target_arch = "wasm32")]
    {
        let AppBackend::Remote(remote) = backend;
        let bytes = remote.memo_file(&id).await?;
        akapela_audio::WebEngine::decode(bytes).await.map_err(akapela_core::Error::unexpected)
    }
}

#[component]
pub fn MemosPage() -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut memos = use_signal(|| None::<Vec<MemoWithJob>>);
    let mut load_error = use_signal(|| None::<ErrorText>);
    let mut presets = use_signal(Vec::<MemoPreset>::new);
    let mut settings = use_signal(|| None::<AppSettings>);
    let mut query = use_signal(String::new);
    let mut selected = use_signal(|| None::<String>);
    let mut recording = use_signal(|| false);
    // Bumped by a change made here, so the list is read again at once.
    let mut refresh = use_signal(|| 0u64);

    use_future(move || {
        let backend = backend.clone();
        async move {
            settings.set(Some(backend.settings().await.unwrap_or_default()));
            if let Ok(list) = backend.memo_presets().await {
                presets.set(list);
            }
            loop {
                match backend.memos(String::new()).await {
                    Ok(list) => {
                        memos.set(Some(list));
                        load_error.set(None);
                    }
                    Err(error) => load_error.set(Some(t.describe_error(&error, Some(&t.t("memos.loadFailed"))))),
                }
                // Follow an export while one runs; otherwise wait for a change.
                let busy = memos.peek().as_ref().is_some_and(|list| list.iter().any(exporting));
                let seen = *refresh.peek();
                let mut waited = Duration::ZERO;
                loop {
                    crate::timer::sleep(Duration::from_millis(250)).await;
                    waited += Duration::from_millis(250);
                    if *refresh.peek() != seen || (busy && waited >= Duration::from_secs(1)) || waited >= IDLE_REFRESH {
                        break;
                    }
                }
            }
        }
    });

    let mut replace = move |memo: MemoWithJob| {
        if let Some(list) = memos.write().as_mut() {
            match list.iter_mut().find(|entry| entry.memo.id == memo.memo.id) {
                Some(entry) => *entry = memo,
                None => list.insert(0, memo),
            }
        }
        *refresh.write() += 1;
    };

    let list = memos.read().clone();
    let typed = query.read().clone();
    let current = selected.read().clone().and_then(|id| list.as_ref()?.iter().find(|m| m.memo.id == id).cloned());
    let loaded = settings.read().clone();

    rsx! {
        main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
            div { class: "mb-6 flex flex-wrap items-end justify-between gap-4",
                h1 { class: "text-4xl font-black leading-none tracking-tight sm:text-5xl", {t.t("nav.memos")} }
                PrimaryButton {
                    disabled: recording(),
                    onclick: move |_| {
                        selected.set(None);
                        recording.set(true);
                    },
                    Icon { name: IconName::Mic, class: "size-4" }
                    {t.t("memos.newMemo")}
                }
            }
            div { class: "grid items-start gap-6 md:grid-cols-[minmax(0,20rem)_minmax(0,1fr)] lg:grid-cols-[minmax(0,24rem)_minmax(0,1fr)]",
                section { class: "flex min-w-0 flex-col gap-3",
                    label { class: "flex h-11 items-center gap-2 rounded-pill bg-surface-mid px-4 text-text-muted focus-within:shadow-[var(--shadow-inset-border)]",
                        Icon { name: IconName::Search, class: "size-4 shrink-0" }
                        input {
                            r#type: "search",
                            class: "min-w-0 flex-1 bg-transparent text-sm text-text placeholder:text-text-muted focus:outline-none",
                            placeholder: t.t("memos.search"),
                            "aria-label": t.t("memos.searchLabel"),
                            value: "{typed}",
                            oninput: move |event| query.set(event.value()),
                        }
                    }
                    ErrorMessage { error: load_error() }
                    MemoList {
                        memos: list.clone(),
                        query: typed.clone(),
                        selected: selected(),
                        onselect: move |id: String| {
                            recording.set(false);
                            selected.set(Some(id));
                        },
                    }
                }
                if recording() {
                    Sheet { onclose: move |_| recording.set(false),
                        if let Some(loaded) = loaded.clone() {
                            RecordMemo {
                                processing: loaded.mic_processing_default,
                                monitoring: loaded.monitoring_default,
                                presets: presets(),
                                oncreated: move |memo: MemoWithJob| {
                                    let id = memo.memo.id.clone();
                                    replace(memo);
                                    recording.set(false);
                                    selected.set(Some(id));
                                },
                            }
                        } else {
                            Icon { name: IconName::LoaderCircle, class: "size-5 animate-spin text-text-muted" }
                        }
                    }
                } else if let Some(memo) = current {
                    Sheet { onclose: move |_| selected.set(None),
                        MemoEditor {
                            key: "{memo.memo.id}",
                            memo: memo.clone(),
                            presets: presets(),
                            formats: loaded.as_ref().map(|s| s.audio_formats.clone()).unwrap_or_default(),
                            default_format: loaded.as_ref().map(|s| s.audio_format).unwrap_or_default(),
                            onchange: move |memo: MemoWithJob| replace(memo),
                            ondelete: move |id: String| {
                                if let Some(list) = memos.write().as_mut() {
                                    list.retain(|entry| entry.memo.id != id);
                                }
                                selected.set(None);
                            },
                            onpresets: move |list: Vec<MemoPreset>| presets.set(list),
                        }
                    }
                } else {
                    div { class: "hidden md:block",
                        Panel { p { class: "text-sm text-text-muted", {t.t("memos.pickOne")} } }
                    }
                }
            }
        }
    }
}

/// Beside the list on a wide screen; a sheet over it on a phone.
#[component]
fn Sheet(onclose: EventHandler<()>, children: Element) -> Element {
    let t = use_t();
    rsx! {
        div {
            class: "fixed inset-0 z-30 bg-black/60 md:hidden",
            role: "presentation",
            onclick: move |_| onclose.call(()),
        }
        section { class: "fixed inset-x-0 bottom-0 z-30 max-h-[88dvh] min-w-0 overflow-y-auto rounded-t-[24px] bg-surface p-5 pb-10 shadow-[var(--shadow-heavy)] md:static md:z-auto md:max-h-none md:overflow-visible md:rounded-[20px] md:pb-5 md:shadow-none",
            div { class: "mb-2 flex justify-end md:hidden",
                button {
                    r#type: "button",
                    class: "flex size-9 items-center justify-center rounded-full text-text-muted transition hover:text-text",
                    "aria-label": t.t("memos.close"),
                    onclick: move |_| onclose.call(()),
                    Icon { name: IconName::X, class: "size-4" }
                }
            }
            {children}
        }
    }
}

#[component]
fn MemoList(
    memos: Option<Vec<MemoWithJob>>,
    query: String,
    selected: Option<String>,
    onselect: EventHandler<String>,
) -> Element {
    let t = use_t();
    let Some(memos) = memos else {
        return rsx! { Icon { name: IconName::LoaderCircle, class: "size-5 animate-spin text-text-muted" } };
    };
    if memos.is_empty() {
        return rsx! { p { class: "rounded-[20px] bg-surface p-5 text-sm text-text-muted", {t.t("memos.empty")} } };
    }
    let shown: Vec<MemoWithJob> = memos.into_iter().filter(|memo| memo_matches(&memo.memo, &query)).collect();
    if shown.is_empty() {
        return rsx! {
            p { class: "rounded-[20px] bg-surface p-5 text-sm text-text-muted",
                {t.with("memos.noMatch", &[("query", query.trim().into())])}
            }
        };
    }
    let now = now_ms();
    rsx! {
        p { class: "px-1 text-xs font-bold text-text-muted", {t.plural("memos.count", shown.len() as i64, &[])} }
        ul { class: "flex flex-col gap-1.5",
            for memo in shown {
                li { key: "{memo.memo.id}",
                    MemoRow {
                        active: selected.as_deref() == Some(memo.memo.id.as_str()),
                        when: format_short_date(memo.memo.created_at, now, &t),
                        memo: memo.clone(),
                        onselect,
                    }
                }
            }
        }
    }
}

#[component]
fn MemoRow(memo: MemoWithJob, active: bool, when: String, onselect: EventHandler<String>) -> Element {
    let t = use_t();
    let look = if active { "bg-card shadow-[var(--shadow-inset-border)]" } else { "bg-surface hover:bg-surface-mid" };
    let id = memo.memo.id.clone();
    let length = clock(memo.memo.trimmed_ms());
    rsx! {
        button {
            r#type: "button",
            class: "flex w-full items-center gap-3 rounded-[16px] p-3 text-left transition {look}",
            "aria-current": if active { "true" } else { "false" },
            onclick: move |_| onselect.call(id.clone()),
            span { class: "flex size-10 shrink-0 items-center justify-center rounded-full bg-surface-mid text-violet",
                Icon { name: IconName::Mic, class: "size-4" }
            }
            span { class: "flex min-w-0 flex-1 flex-col",
                span { class: "truncate text-sm font-bold text-text", "{memo.memo.name}" }
                span { class: "truncate text-xs text-text-muted",
                    {t.with("memos.summary", &[("date", when.as_str().into()), ("length", length.as_str().into())])}
                }
                if !memo.memo.note.is_empty() {
                    span { class: "truncate text-xs text-text-muted", "{memo.memo.note}" }
                }
            }
            if exporting(&memo) {
                Icon { name: IconName::LoaderCircle, class: "size-4 shrink-0 animate-spin text-text-muted" }
            }
        }
    }
}

/// Recording a Memo: the big clock, the level, the microphone's choices, and
/// the Memo Sound it is heard through while monitoring.
#[component]
fn RecordMemo(
    processing: bool,
    monitoring: bool,
    presets: Vec<MemoPreset>,
    oncreated: EventHandler<MemoWithJob>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = use_player();
    let prefs = use_prefs();
    let recorder = use_recorder(processing, monitoring);
    let mut sound = use_signal(MemoSound::default);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);
    // The Memo whose save failed, kept so a retry does not re-record it.
    let mut pending = use_signal(|| None::<(MemoMeta, Audio)>);

    use_hook(move || {
        player.pause();
        #[cfg(not(target_arch = "wasm32"))]
        recorder.prepare(prefs);
    });
    use_effect(move || {
        let settings = sound().settings();
        player.set_monitor_sound(Some((settings.tone, settings.effects)));
    });
    use_drop(move || player.set_monitor_sound(None));

    let save = {
        let backend = backend.clone();
        move || {
            let Some((meta, audio)) = pending.peek().clone() else { return };
            let backend = backend.clone();
            saving.set(true);
            error.set(None);
            spawn(async move {
                match backend.create_memo(meta, audio).await {
                    Ok(memo) => {
                        pending.set(None);
                        oncreated.call(memo);
                    }
                    Err(failure) => error.set(Some(t.describe_error(&failure, Some(&t.t("memos.saveFailed"))))),
                }
                saving.set(false);
            });
        }
    };
    let stop = {
        let save = save.clone();
        move |_| {
            let mut save = save.clone();
            spawn(async move {
                let Some(audio) = recorder.finish_memo().await else {
                    error.set(Some(ErrorText { message: t.t("memos.nothingCaptured"), details: None }));
                    return;
                };
                let meta = MemoMeta { name: format_date(now_ms(), &t), note: String::new(), sound: sound() };
                pending.set(Some((meta, audio)));
                save();
            });
        }
    };

    let state = recorder.state.read().clone();
    let input = player.input.read().clone();
    let busy = saving() || state.phase == RecordPhase::Encoding;
    let live = state.phase == RecordPhase::Recording;
    let fraction = if live { meter_fraction(input.peak, input.rms) } else { 0.0 };
    let selected = state.selected.clone().unwrap_or_else(|| input.device.clone());
    let native_failure = input.error.clone().filter(|_| !cfg!(target_arch = "wasm32"));

    rsx! {
        div { class: "flex flex-col items-center gap-5 py-2 text-center",
            h2 { class: "text-lg font-semibold", {t.t("memos.newMemo")} }
            p {
                class: "text-6xl font-black tabular-nums tracking-tight sm:text-7xl",
                class: if live { "text-text" } else { "text-text-muted" },
                role: "timer",
                {clock(if live { input.recorded_ms } else { 0 })}
            }
            div {
                class: "h-2 w-full max-w-xs overflow-hidden rounded-pill bg-card",
                role: "meter",
                "aria-label": t.t("record.level"),
                "aria-valuenow": "{(fraction * 100.0).round()}",
                "aria-valuemin": "0",
                "aria-valuemax": "100",
                div { class: "h-full rounded-pill bg-rec transition-[width] duration-75", style: "width: {fraction * 100.0}%" }
            }
            if let Some(details) = native_failure {
                ErrorMessage { error: Some(ErrorText { message: t.t("record.noMic"), details: Some(details) }) }
            } else if state.permission != MicPermission::Granted {
                button {
                    r#type: "button",
                    class: "inline-flex h-14 items-center gap-2 rounded-pill bg-card px-6 text-sm font-bold text-text transition hover:bg-card-alt disabled:opacity-60",
                    disabled: state.permission == MicPermission::Requesting,
                    onclick: move |_| {
                        #[cfg(target_arch = "wasm32")]
                        recorder.enable_microphone(prefs, t);
                    },
                    if state.permission == MicPermission::Requesting {
                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                    } else {
                        Icon { name: IconName::Mic, class: "size-4" }
                    }
                    {t.t("record.enable")}
                }
                ErrorMessage { error: state.error.clone() }
            } else {
                if state.phase == RecordPhase::Idle && !busy {
                    div { class: "flex flex-wrap items-center justify-center gap-2",
                        if state.devices.len() > 1 {
                            select {
                                class: "h-9 max-w-52 truncate rounded-pill bg-card px-4 text-xs font-bold text-text focus:outline-none",
                                "aria-label": t.t("record.microphone"),
                                onchange: move |event| recorder.select_device(event.value(), prefs, t),
                                for (index, device) in state.devices.iter().enumerate() {
                                    option { key: "{device.id}", value: "{device.id}", selected: device.id == selected,
                                        {device_label(device, index, t)}
                                    }
                                }
                            }
                        }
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
                }
                if live {
                    button {
                        r#type: "button",
                        class: "flex size-24 items-center justify-center rounded-full bg-rec text-white shadow-[0_0_36px_color-mix(in_srgb,var(--color-rec)_55%,transparent)] ring-4 ring-rec/25 transition hover:brightness-110",
                        "aria-label": t.t("memos.stop"),
                        title: t.t("memos.stop"),
                        onclick: stop,
                        Icon { name: IconName::Square, class: "size-8 fill-current" }
                    }
                    p { class: "flex items-center gap-2 text-xs font-extrabold text-rec",
                        span { class: "size-2 animate-pulse rounded-full bg-rec", "aria-hidden": "true" }
                        {t.t("memos.recording")}
                    }
                } else if busy {
                    p { class: "flex items-center gap-2 text-sm font-bold text-text",
                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                        {t.t("memos.saving")}
                    }
                } else if pending.read().is_some() {
                    div { class: "flex flex-col items-center gap-2",
                        ErrorMessage { error: error() }
                        SecondaryButton { onclick: move |_| save.clone()(),
                            Icon { name: IconName::RotateCcw, class: "size-4" }
                            {t.t("common.retry")}
                        }
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "flex size-24 items-center justify-center rounded-full bg-rec text-white shadow-[0_0_36px_color-mix(in_srgb,var(--color-rec)_55%,transparent)] ring-4 ring-rec/25 transition hover:brightness-110",
                        "aria-label": t.t("memos.record"),
                        title: t.t("memos.record"),
                        onclick: move |_| {
                            error.set(None);
                            recorder.start_memo();
                        },
                        span { class: "size-8 rounded-full bg-white" }
                    }
                    ErrorMessage { error: error().or(state.error.clone()) }
                }
            }
            div { class: "flex w-full flex-col items-center gap-2 pt-2",
                p { class: "text-xs font-bold text-text-muted", {t.t("memos.recordSound")} }
                div { class: "flex flex-wrap justify-center gap-2",
                    for preset in presets.iter().cloned() {
                        Chip {
                            key: "{preset.id}",
                            active: sound() == preset.sound,
                            onclick: move |_| {
                                let next = if sound() == preset.sound { MemoSound::default() } else { preset.sound };
                                sound.set(next);
                            },
                            {preset_name(&preset, t)}
                        }
                    }
                }
                if state.monitoring {
                    p { class: "max-w-xs text-xs text-text-muted",
                        if cfg!(target_arch = "wasm32") { {t.t("memos.browserLive")} } else { {t.t("memos.liveNoPitch")} }
                    }
                }
            }
        }
    }
}

/// One Memo: its name and note, the waveform with its trim, the transport,
/// export, and its Memo Sound.
#[component]
fn MemoEditor(
    memo: MemoWithJob,
    presets: Vec<MemoPreset>,
    formats: Vec<AudioFormat>,
    default_format: AudioFormat,
    onchange: EventHandler<MemoWithJob>,
    ondelete: EventHandler<String>,
    onpresets: EventHandler<Vec<MemoPreset>>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let player = use_player();
    let id = memo.memo.id.clone();
    // What the singer is shaping; saved shortly after they stop.
    let mut draft = use_signal(|| memo.memo.clone());
    let mut audio = use_signal(|| None::<Arc<Audio>>);
    let mut bars = use_signal(Vec::<f32>::new);
    let mut audio_error = use_signal(|| None::<ErrorText>);
    let mut error = use_signal(|| None::<ErrorText>);
    let sound = use_hook(|| CopyValue::new(None::<Sound>));
    let mut playing = use_signal(|| false);
    // Where the playhead is in the recording, whatever the trim.
    let mut position = use_signal(|| memo.memo.trim_start_ms);
    let changes = use_hook(|| CopyValue::new(0u64));
    let mut renaming = use_signal(|| None::<String>);
    let mut note = use_signal(|| memo.memo.note.clone());
    let mut confirm_delete = use_signal(|| false);
    let mut deleting = use_signal(|| false);

    use_hook({
        let (backend, id) = (backend.clone(), id.clone());
        move || {
            spawn(async move {
                match load_memo_audio(&backend, id).await {
                    Ok(loaded) => {
                        bars.set(waveform(&loaded, WAVEFORM_BARS));
                        audio.set(Some(Arc::new(loaded)));
                    }
                    Err(failure) => audio_error.set(Some(t.describe_error(&failure, Some(&t.t("memos.audioFailed"))))),
                }
            });
        }
    });
    // Follow the engine while this Memo has it, and stop at the trim's end.
    use_future(move || async move {
        loop {
            if let Some(engine) = sound.peek().clone() {
                let status = engine.status();
                let at = (status.position_seconds * 1000.0).round() as i64;
                let (start, end) = (draft.peek().trim_start_ms, draft.peek().trim_end());
                if status.playing && at >= end {
                    engine.pause();
                    let _ = engine.seek(start as f64 / 1000.0);
                    position.set(start);
                    playing.set(false);
                } else {
                    if *position.peek() != at && status.playing {
                        position.set(at);
                    }
                    if *playing.peek() != status.playing {
                        playing.set(status.playing);
                    }
                }
            }
            let every = if *playing.peek() { 50 } else { 250 };
            crate::timer::sleep(Duration::from_millis(every)).await;
        }
    });
    use_drop(move || {
        if let Some(engine) = sound.peek().clone() {
            engine.stop();
            engine.clear_memo_sound();
        }
    });

    // Saves the trim and the Memo Sound once the singer stops moving them.
    let shape = {
        let (backend, id) = (backend.clone(), id.clone());
        move |next: Memo| {
            let sound_changed = next.sound != draft.peek().sound;
            draft.set(next.clone());
            if sound_changed && let Some(engine) = sound.peek().as_ref() {
                engine.set_memo_sound(next.sound.settings());
            }
            let mut changes = changes;
            *changes.write() += 1;
            let change = *changes.peek();
            let (backend, id) = (backend.clone(), id.clone());
            spawn(async move {
                crate::timer::sleep(SAVE_DEBOUNCE).await;
                if *changes.peek() != change {
                    return;
                }
                match backend.update_memo(id, shape_update(&draft.peek())).await {
                    Ok(saved) => {
                        error.set(None);
                        onchange.call(saved);
                    }
                    Err(failure) => error.set(Some(not_saved(&failure, t))),
                }
            });
        }
    };
    // Saves a name or a note at once.
    let save_text = {
        let (backend, id) = (backend.clone(), id.clone());
        move |update: MemoUpdate| {
            let (backend, id) = (backend.clone(), id.clone());
            spawn(async move {
                match backend.update_memo(id, update).await {
                    Ok(saved) => {
                        error.set(None);
                        draft.with_mut(|draft| {
                            draft.name = saved.memo.name.clone();
                            draft.note = saved.memo.note.clone();
                        });
                        onchange.call(saved);
                    }
                    Err(failure) => error.set(Some(not_saved(&failure, t))),
                }
            });
        }
    };

    let mut seek = move |to: i64| {
        let (start, end) = (draft.peek().trim_start_ms, draft.peek().trim_end());
        let to = to.clamp(start, end);
        position.set(to);
        if let Some(engine) = sound.peek().as_ref() {
            let _ = engine.seek(to as f64 / 1000.0);
        }
    };
    let toggle = move |_| {
        let Some(loaded) = audio.peek().clone() else { return };
        if *playing.peek() {
            if let Some(engine) = sound.peek().as_ref() {
                engine.pause();
            }
            playing.set(false);
            return;
        }
        let mut borrowed = sound;
        if borrowed.peek().is_none() {
            let engine = player.lend_sound();
            engine.load_memo((*loaded).clone(), draft.peek().sound.settings());
            *borrowed.write() = Some(engine);
        }
        let Some(engine) = borrowed.peek().clone() else { return };
        let (start, end) = (draft.peek().trim_start_ms, draft.peek().trim_end());
        let from = if *position.peek() < start || *position.peek() >= end - 50 { start } else { *position.peek() };
        position.set(from);
        let _ = engine.seek(from as f64 / 1000.0);
        match engine.play() {
            Ok(()) => playing.set(true),
            Err(details) => error.set(Some(ErrorText { message: t.t("player.engineFailed"), details: Some(details) })),
        }
    };

    let current = draft.read().clone();
    let duration = current.duration_ms.max(1);
    let (start, end) = (current.trim_start_ms, current.trim_end());
    let percent = |ms: i64| ms as f64 / duration as f64 * 100.0;
    let elapsed = (position() - start).clamp(0, current.trimmed_ms());
    let summary = t.with(
        "memos.summary",
        &[
            ("date", format_date(current.created_at, &t).as_str().into()),
            ("length", clock(current.duration_ms).as_str().into()),
        ],
    );
    let loaded = audio.read().is_some();

    rsx! {
        div { class: "flex min-w-0 flex-col gap-5",
            // Name, date · length, and what can be done with it.
            div { class: "flex flex-col gap-3",
                if let Some(typed) = renaming() {
                    form {
                        class: "flex flex-wrap items-center gap-2",
                        onsubmit: {
                            let save_text = save_text.clone();
                            move |event: FormEvent| {
                                event.prevent_default();
                                let name = renaming.peek().clone().unwrap_or_default();
                                if !name.trim().is_empty() {
                                    save_text(MemoUpdate { name: Some(name.trim().to_owned()), ..MemoUpdate::default() });
                                }
                                renaming.set(None);
                            }
                        },
                        input {
                            class: "h-11 min-w-0 flex-1 rounded-pill bg-surface-mid px-4 text-base font-bold text-text focus:outline-none focus:shadow-[var(--shadow-inset-border)]",
                            "aria-label": t.t("memos.name"),
                            value: "{typed}",
                            maxlength: "200",
                            onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                            oninput: move |event| renaming.set(Some(event.value())),
                            onkeydown: move |event| if event.key() == Key::Escape { renaming.set(None) },
                        }
                        button {
                            r#type: "submit",
                            class: "inline-flex h-11 items-center rounded-pill bg-accent px-5 text-sm font-bold text-accent-ink transition hover:brightness-110",
                            {t.t("memos.save")}
                        }
                    }
                } else {
                    div { class: "min-w-0",
                        h2 { class: "truncate text-2xl font-black tracking-tight", "{current.name}" }
                        p { class: "text-sm text-text-muted", "{summary}" }
                    }
                }
                div { class: "flex flex-wrap items-center gap-2",
                    if renaming.read().is_none() {
                        SecondaryButton { onclick: move |_| renaming.set(Some(draft.peek().name.clone())),
                            Icon { name: IconName::Pencil, class: "size-4" }
                            {t.t("memos.rename")}
                        }
                    }
                    ExportControl { memo: memo.clone(), formats, default_format, onchange }
                    button {
                        r#type: "button",
                        class: "inline-flex h-10 items-center gap-2 rounded-pill px-4 text-sm font-bold text-text-muted transition hover:text-negative",
                        onclick: move |_| confirm_delete.set(true),
                        Icon { name: IconName::Trash2, class: "size-4" }
                        {t.t("memos.delete")}
                    }
                }
            }

            // The waveform with its trim handles, and the transport.
            div { class: "flex flex-col gap-2",
                div { class: "relative h-28 w-full overflow-hidden rounded-[14px] bg-card", style: "--trim-height: 7rem",
                    div { class: "absolute inset-0 flex items-center gap-px px-[5px]", "aria-hidden": "true",
                        for (index, peak) in bars.read().iter().enumerate() {
                            {
                                let at = (index as f64 + 0.5) / WAVEFORM_BARS as f64 * duration as f64;
                                let inside = at >= start as f64 && at <= end as f64;
                                let look = if inside { "bg-text/70" } else { "bg-text-muted/25" };
                                let height = (peak * 92.0).max(3.0);
                                rsx! { span { key: "{index}", class: "flex-1 rounded-full {look}", style: "height: {height}%" } }
                            }
                        }
                    }
                    if !loaded {
                        div { class: "absolute inset-0 flex items-center justify-center",
                            if audio_error.read().is_none() {
                                Icon { name: IconName::LoaderCircle, class: "size-5 animate-spin text-text-muted" }
                            }
                        }
                    }
                    div { class: "pointer-events-none absolute inset-y-0 left-0 bg-black/40", style: "width: {percent(start)}%" }
                    div { class: "pointer-events-none absolute inset-y-0 right-0 bg-black/40", style: "width: {100.0 - percent(end)}%" }
                    if loaded {
                        div { class: "pointer-events-none absolute inset-y-0 w-0.5 bg-rec", style: "left: {percent(position())}%" }
                    }
                    input {
                        r#type: "range",
                        class: "range-trim absolute inset-0 w-full",
                        min: "0",
                        max: "{current.duration_ms}",
                        step: "10",
                        value: "{start}",
                        disabled: !loaded,
                        "aria-label": t.t("memos.trimStart"),
                        oninput: {
                            let mut shape = shape.clone();
                            move |event: FormEvent| {
                            let Ok(value) = event.value().parse::<f64>() else { return };
                            let mut next = draft.peek().clone();
                            let (start, end) = clamp_trim(value as i64, next.trim_end(), next.duration_ms, true);
                            (next.trim_start_ms, next.trim_end_ms) = (start, Some(end));
                            shape(next);
                            if *position.peek() < start {
                                seek(start);
                            }
                        }},
                    }
                    input {
                        r#type: "range",
                        class: "range-trim absolute inset-0 w-full",
                        min: "0",
                        max: "{current.duration_ms}",
                        step: "10",
                        value: "{end}",
                        disabled: !loaded,
                        "aria-label": t.t("memos.trimEnd"),
                        oninput: {
                            let mut shape = shape.clone();
                            move |event: FormEvent| {
                            let Ok(value) = event.value().parse::<f64>() else { return };
                            let mut next = draft.peek().clone();
                            let (start, end) = clamp_trim(next.trim_start_ms, value as i64, next.duration_ms, false);
                            (next.trim_start_ms, next.trim_end_ms) = (start, Some(end));
                            shape(next);
                            if *position.peek() > end {
                                seek(start);
                            }
                        }},
                    }
                }
                p { class: "text-xs text-text-muted", {t.t("memos.trimHint")} }
                ErrorMessage { error: audio_error() }
                div { class: "flex items-center justify-center gap-4",
                    button {
                        r#type: "button",
                        class: "flex size-11 items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-50",
                        "aria-label": t.t("memos.back5"),
                        disabled: !loaded,
                        onclick: move |_| seek(*position.peek() - SKIP_MS),
                        Icon { name: IconName::ChevronsLeft, class: "size-5" }
                    }
                    button {
                        r#type: "button",
                        class: "flex size-14 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-50",
                        "aria-label": if playing() { t.t("memos.pause") } else { t.t("memos.play") },
                        disabled: !loaded,
                        onclick: toggle,
                        Icon { name: if playing() { IconName::Pause } else { IconName::Play }, class: "size-6" }
                    }
                    button {
                        r#type: "button",
                        class: "flex size-11 items-center justify-center rounded-full bg-surface-mid text-text transition hover:bg-card disabled:opacity-50",
                        "aria-label": t.t("memos.forward5"),
                        disabled: !loaded,
                        onclick: move |_| seek(*position.peek() + SKIP_MS),
                        Icon { name: IconName::ChevronsRight, class: "size-5" }
                    }
                }
                p { class: "text-center text-sm font-bold tabular-nums text-text-muted",
                    "{clock(elapsed)} / {clock(current.trimmed_ms())}"
                }
            }

            textarea {
                class: "min-h-20 w-full rounded-[12px] bg-surface-mid p-3 text-sm text-text placeholder:text-text-muted focus:outline-none focus:shadow-[var(--shadow-inset-border)]",
                "aria-label": t.t("memos.note"),
                placeholder: t.t("memos.notePlaceholder"),
                maxlength: "2000",
                value: "{note}",
                oninput: move |event| note.set(event.value()),
                onchange: {
                    let save_text = save_text.clone();
                    move |_| {
                        let typed = note.peek().clone();
                        if typed != draft.peek().note {
                            save_text(MemoUpdate { note: Some(typed), ..MemoUpdate::default() });
                        }
                    }
                },
            }

            MemoEffects {
                sound: current.sound,
                presets,
                onsound: {
                    let mut shape = shape.clone();
                    move |next: MemoSound| {
                        let mut memo = draft.peek().clone();
                        memo.sound = next;
                        shape(memo);
                    }
                },
                onpresets,
            }
            ErrorMessage { error: error() }
        }
        ConfirmDialog {
            open: confirm_delete(),
            title: t.t("memos.deleteTitle"),
            message: t.with("memos.deleteMessage", &[("name", current.name.as_str().into())]),
            confirm_label: t.t("memos.delete"),
            busy: deleting(),
            oncancel: move |_| confirm_delete.set(false),
            onconfirm: {
                let (backend, id) = (backend.clone(), id.clone());
                move |_| {
                    let (backend, id) = (backend.clone(), id.clone());
                    deleting.set(true);
                    spawn(async move {
                        match backend.delete_memo(id.clone()).await {
                            Ok(()) => ondelete.call(id),
                            Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                        }
                        deleting.set(false);
                        confirm_delete.set(false);
                    });
                }
            },
        }
    }
}

fn not_saved(failure: &akapela_core::Error, t: Translator) -> ErrorText {
    let reason = t.describe_error(failure, None);
    ErrorText {
        message: t.with("memos.changeNotSaved", &[("reason", reason.message.as_str().into())]),
        details: reason.details,
    }
}

/// Export: the format to render into, how far the Job has got, and the file.
#[component]
fn ExportControl(
    memo: MemoWithJob,
    formats: Vec<AudioFormat>,
    default_format: AudioFormat,
    onchange: EventHandler<MemoWithJob>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut choosing = use_signal(|| false);
    let mut asking = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);
    let id = memo.memo.id.clone();
    let job = memo.job.clone();
    let running = exporting(&memo);
    // Your Audio Format first, then the others.
    let mut choices = vec![default_format];
    choices.extend(formats.iter().copied().filter(|format| *format != default_format));

    let export = {
        let (backend, id) = (backend.clone(), id.clone());
        move |format: AudioFormat| {
            let (backend, id) = (backend.clone(), id.clone());
            choosing.set(false);
            asking.set(true);
            error.set(None);
            spawn(async move {
                match backend.export_memo(id, Some(format)).await {
                    Ok(memo) => onchange.call(memo),
                    Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                }
                asking.set(false);
            });
        }
    };

    let status = match job.as_ref().map(|job| (job.state, job.progress)) {
        Some((JobState::Queued, _)) => Some(t.t("memos.exportQueued")),
        Some((JobState::Running, progress)) => Some(t.with("memos.exporting", &[("progress", progress.into())])),
        _ => None,
    };
    let failure = job
        .as_ref()
        .filter(|job| job.state == JobState::Failed)
        .map(|job| t.describe_job_failure(job))
        .map(|reason| ErrorText { message: format!("{} {}", t.t("memos.exportFailed"), reason.message), ..reason });
    let ready = match (memo.memo.export_format, memo.memo.exported_at) {
        (Some(format), Some(_)) if !running => Some(format),
        _ => None,
    };

    rsx! {
        div { class: "relative",
            SecondaryButton { disabled: running || asking(), onclick: move |_| choosing.set(!choosing()),
                if running || asking() {
                    Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                } else {
                    Icon { name: IconName::Upload, class: "size-4" }
                }
                {t.t("memos.export")}
                Icon { name: IconName::ChevronDown, class: "size-3.5" }
            }
            if choosing() {
                div { class: "absolute left-0 top-12 z-20 flex min-w-56 flex-col rounded-[16px] bg-card p-1.5 shadow-[var(--shadow-heavy)]",
                    role: "menu",
                    for (index, format) in choices.iter().copied().enumerate() {
                        button {
                            key: "{format.as_str()}",
                            r#type: "button",
                            role: "menuitem",
                            class: "rounded-[12px] px-3 py-2 text-left text-sm font-bold text-text transition hover:bg-surface-mid",
                            onclick: {
                                let mut export = export.clone();
                                move |_| export(format)
                            },
                            if index == 0 {
                                {t.with("memos.yourFormat", &[("format", format.label().into())])}
                            } else {
                                "{format.label()}"
                            }
                        }
                    }
                }
            }
        }
        if let Some(status) = status {
            span { class: "text-xs font-bold text-text-muted", "{status}" }
        }
        if let Some(format) = ready {
            DownloadExport { memo: memo.memo.clone(), format }
        }
        if failure.is_some() || error.read().is_some() {
            div { class: "basis-full", ErrorMessage { error: error().or(failure) } }
        }
    }
}

/// The exported file: a link in a browser, a save dialog on a computer.
#[component]
fn DownloadExport(memo: Memo, format: AudioFormat) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let label = t.with("memos.download", &[("format", format.label().into())]);
    let class = "inline-flex h-10 items-center justify-center gap-2 rounded-pill bg-surface-mid px-5 text-sm font-bold text-text transition hover:bg-card";
    let file_name = akapela_core::memo_export_file_name(&memo.name, format);
    let _ = (&backend, &file_name);

    #[cfg(target_arch = "wasm32")]
    return rsx! {
        a { href: backend.memo_export_url(&memo.id), download: "{file_name}", class,
            Icon { name: IconName::Download, class: "size-4" }
            "{label}"
        }
    };

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    {
        let mut saving = use_signal(|| false);
        let mut error = use_signal(|| None::<ErrorText>);
        rsx! {
            button {
                r#type: "button",
                class,
                disabled: saving(),
                onclick: move |_| {
                    let (backend, id, name) = (backend.clone(), memo.id.clone(), file_name.clone());
                    spawn(async move {
                        let extension = format.as_str();
                        let Some(file) = rfd::AsyncFileDialog::new().set_file_name(&name).add_filter(extension, &[extension]).save_file().await else {
                            return;
                        };
                        saving.set(true);
                        error.set(None);
                        let written = match backend.memo_export(id).await {
                            Ok(bytes) => std::fs::write(file.path(), bytes).map_err(|e| akapela_core::Error::unexpected(e.to_string())),
                            Err(failure) => Err(failure),
                        };
                        if let Err(failure) = written {
                            error.set(Some(t.describe_error(&failure, None)));
                        }
                        saving.set(false);
                    });
                },
                if saving() {
                    Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                } else {
                    Icon { name: IconName::Download, class: "size-4" }
                }
                "{label}"
            }
            if error.read().is_some() {
                div { class: "basis-full", ErrorMessage { error: error() } }
            }
        }
    }

    #[cfg(target_os = "android")]
    {
        let _ = (t, label, class, memo);
        rsx! {}
    }
}

/// The Memo Sound: C's preset chips, then a card per group with its switch.
#[component]
fn MemoEffects(
    sound: MemoSound,
    presets: Vec<MemoPreset>,
    onsound: EventHandler<MemoSound>,
    onpresets: EventHandler<Vec<MemoPreset>>,
) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut naming = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<ErrorText>);
    let matching = presets.iter().find(|preset| preset.sound == sound).cloned();
    let language = t.language;
    let set = move |change: &dyn Fn(&mut MemoSound)| {
        let mut next = sound;
        change(&mut next);
        onsound.call(next);
    };

    let reload = {
        let backend = backend.clone();
        move || {
            let backend = backend.clone();
            spawn(async move {
                if let Ok(list) = backend.memo_presets().await {
                    onpresets.call(list);
                }
            });
        }
    };
    let save_preset = {
        let (backend, reload) = (backend.clone(), reload.clone());
        move |name: String| {
            let (backend, reload) = (backend.clone(), reload.clone());
            spawn(async move {
                match backend.create_memo_preset(MemoPresetCreate { name, sound }).await {
                    Ok(_) => {
                        naming.set(None);
                        error.set(None);
                        reload();
                    }
                    Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                }
            });
        }
    };
    let delete_preset = {
        let (backend, reload) = (backend.clone(), reload.clone());
        move |id: String| {
            let (backend, reload) = (backend.clone(), reload.clone());
            spawn(async move {
                match backend.delete_memo_preset(id).await {
                    Ok(()) => {
                        error.set(None);
                        reload();
                    }
                    Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                }
            });
        }
    };

    rsx! {
        section { class: "flex flex-col gap-3",
            h3 { class: "text-base font-semibold", {t.t("memos.effects")} }
            div { class: "flex flex-wrap items-center gap-2",
                for preset in presets.iter().cloned() {
                    div { key: "{preset.id}", class: "flex items-center",
                        Chip { active: matching.as_ref().is_some_and(|m| m.id == preset.id), onclick: move |_| onsound.call(preset.sound),
                            {preset_name(&preset, t)}
                        }
                        if !preset.built_in && matching.as_ref().is_some_and(|m| m.id == preset.id) {
                            button {
                                r#type: "button",
                                class: "-ml-1 flex size-8 items-center justify-center rounded-full text-text-muted transition hover:text-negative",
                                "aria-label": t.with("memos.deletePreset", &[("name", preset.name.as_str().into())]),
                                onclick: {
                                    let (delete_preset, id) = (delete_preset.clone(), preset.id.clone());
                                    move |_| delete_preset(id.clone())
                                },
                                Icon { name: IconName::X, class: "size-3.5" }
                            }
                        }
                    }
                }
                if matching.is_none() {
                    span { class: "inline-flex h-9 items-center rounded-pill bg-accent px-4 text-sm font-bold text-accent-ink",
                        {t.t("memos.custom")}
                    }
                }
                if let Some(typed) = naming() {
                    form {
                        class: "flex items-center gap-2",
                        onsubmit: {
                            let save_preset = save_preset.clone();
                            move |event: FormEvent| {
                                event.prevent_default();
                                let name = naming.peek().clone().unwrap_or_default().trim().to_owned();
                                if !name.is_empty() {
                                    save_preset.clone()(name);
                                }
                            }
                        },
                        input {
                            class: "h-9 w-40 rounded-pill bg-surface-mid px-4 text-sm text-text focus:outline-none focus:shadow-[var(--shadow-inset-border)]",
                            placeholder: t.t("memos.presetName"),
                            "aria-label": t.t("memos.presetName"),
                            maxlength: "60",
                            value: "{typed}",
                            onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                            oninput: move |event| naming.set(Some(event.value())),
                            onkeydown: move |event| if event.key() == Key::Escape { naming.set(None) },
                        }
                        button {
                            r#type: "submit",
                            class: "inline-flex h-9 items-center rounded-pill bg-accent px-4 text-sm font-bold text-accent-ink transition hover:brightness-110",
                            {t.t("memos.save")}
                        }
                    }
                } else if matching.is_none() {
                    button {
                        r#type: "button",
                        class: "inline-flex h-9 items-center gap-1.5 rounded-pill px-3 text-sm font-bold text-text-muted transition hover:text-text",
                        onclick: move |_| naming.set(Some(String::new())),
                        Icon { name: IconName::Plus, class: "size-3.5" }
                        {t.t("memos.saveAs")}
                    }
                }
            }
            ErrorMessage { error: error() }
            div { class: "grid gap-3 sm:grid-cols-2",
                EffectGroup { title: t.t("memos.groups.eq"), on: sound.eq_on, ontoggle: move |on| set(&|s| s.eq_on = on),
                    SoundSlider { label: t.t("memos.controls.low"), value: sound.low_db, min: -EQ_RANGE_DB, max: EQ_RANGE_DB, shown: signed_db(sound.low_db), disabled: !sound.eq_on, oninput: move |v| set(&|s| s.low_db = v) }
                    SoundSlider { label: t.t("memos.controls.mid"), value: sound.mid_db, min: -EQ_RANGE_DB, max: EQ_RANGE_DB, shown: signed_db(sound.mid_db), disabled: !sound.eq_on, oninput: move |v| set(&|s| s.mid_db = v) }
                    SoundSlider { label: t.t("memos.controls.high"), value: sound.high_db, min: -EQ_RANGE_DB, max: EQ_RANGE_DB, shown: signed_db(sound.high_db), disabled: !sound.eq_on, oninput: move |v| set(&|s| s.high_db = v) }
                }
                EffectGroup { title: t.t("memos.groups.filter"), on: sound.filter_on, ontoggle: move |on| set(&|s| s.filter_on = on),
                    SoundSlider {
                        label: t.t("memos.controls.highpass"),
                        value: sound.highpass_hz,
                        min: HIGHPASS_MIN_HZ,
                        max: HIGHPASS_MAX_HZ,
                        step: 5,
                        shown: if sound.highpass_hz <= HIGHPASS_MIN_HZ { t.t("memos.off") } else { format!("{} Hz", sound.highpass_hz) },
                        disabled: !sound.filter_on,
                        oninput: move |v| set(&|s| s.highpass_hz = v),
                    }
                    SoundSlider {
                        label: t.t("memos.controls.lowpass"),
                        value: sound.lowpass_hz,
                        min: LOWPASS_MIN_HZ,
                        max: LOWPASS_MAX_HZ,
                        step: 100,
                        shown: format_lowpass_hz(sound.lowpass_hz as i64, &t.t("memos.off"), language),
                        disabled: !sound.filter_on,
                        oninput: move |v| set(&|s| s.lowpass_hz = v),
                    }
                }
                EffectGroup { title: t.t("memos.groups.pitch"), on: sound.pitch_on, ontoggle: move |on| set(&|s| s.pitch_on = on),
                    SoundSlider {
                        label: t.t("memos.controls.semitones"),
                        value: sound.pitch_semitones,
                        min: -PITCH_RANGE,
                        max: PITCH_RANGE,
                        shown: format_pitch(sound.pitch_semitones as f64, language),
                        disabled: !sound.pitch_on,
                        oninput: move |v| set(&|s| s.pitch_semitones = v),
                    }
                }
                EffectGroup { title: t.t("memos.groups.reverb"), on: sound.reverb_on, ontoggle: move |on| set(&|s| s.reverb_on = on),
                    SoundSlider {
                        label: t.t("memos.controls.amount"),
                        value: sound.reverb_amount,
                        min: 0,
                        max: REVERB_MAX,
                        shown: format_reverb_amount(sound.reverb_amount as i64),
                        disabled: !sound.reverb_on,
                        oninput: move |v| set(&|s| s.reverb_amount = v),
                    }
                }
            }
        }
    }
}

/// A group of the Memo Sound, with its own on switch.
#[component]
fn EffectGroup(title: String, on: bool, ontoggle: EventHandler<bool>, children: Element) -> Element {
    let track = if on { "bg-accent" } else { "bg-surface-mid" };
    let knob = if on { "translate-x-5 bg-accent-ink" } else { "translate-x-0.5 bg-text-muted" };
    rsx! {
        div { class: "flex flex-col gap-3 rounded-[16px] bg-surface-mid/60 p-4",
            div { class: "flex items-center justify-between gap-3",
                h4 { class: "text-sm font-bold", "{title}" }
                button {
                    r#type: "button",
                    role: "switch",
                    class: "flex h-6 w-11 shrink-0 items-center rounded-pill transition {track}",
                    "aria-checked": "{on}",
                    "aria-label": "{title}",
                    onclick: move |_| ontoggle.call(!on),
                    span { class: "size-5 rounded-full transition {knob}" }
                }
            }
            div { class: if on { "flex flex-col gap-3" } else { "flex flex-col gap-3 opacity-50" }, {children} }
        }
    }
}

#[component]
fn SoundSlider(
    label: String,
    value: i32,
    min: i32,
    max: i32,
    #[props(default = 1)] step: i32,
    shown: String,
    disabled: bool,
    oninput: EventHandler<i32>,
) -> Element {
    rsx! {
        div { class: "flex flex-col gap-1.5",
            div { class: "flex items-center justify-between text-xs",
                span { class: "font-bold text-text-muted", "{label}" }
                span { class: "font-bold tabular-nums text-text", "{shown}" }
            }
            NeonRange {
                value: value as f64,
                min: min as f64,
                max: max as f64,
                step: step as f64,
                label: label.clone(),
                disabled,
                oninput: move |v: f64| oninput.call(v.round() as i32),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akapela_core::i18n::Language;

    #[test]
    fn the_waveform_follows_the_loudest_stretch_and_fills_the_height() {
        let mut samples = vec![0.1f32; 400];
        samples[150] = -0.5;
        let audio = Audio { samples, sample_rate: 8_000, channels: 1 };
        let bars = waveform(&audio, 4);
        assert_eq!(bars, [0.2, 1.0, 0.2, 0.2]);
        assert_eq!(waveform(&Audio { samples: vec![], sample_rate: 8_000, channels: 1 }, 3), [0.0; 3]);
        // More bars than frames still gives every bar a sample.
        assert_eq!(waveform(&Audio { samples: vec![0.5, 0.5], sample_rate: 8_000, channels: 2 }, 3).len(), 3);
    }

    #[test]
    fn a_trim_stays_inside_the_memo_and_never_shorter_than_its_least() {
        assert_eq!(clamp_trim(500, 2_000, 3_000, true), (500, 2_000));
        assert_eq!(clamp_trim(1_990, 2_000, 3_000, true), (1_900, 2_000));
        assert_eq!(clamp_trim(-5, 2_000, 3_000, true), (0, 2_000));
        assert_eq!(clamp_trim(500, 520, 3_000, false), (500, 600));
        assert_eq!(clamp_trim(500, 9_000, 3_000, false), (500, 3_000));
        assert_eq!(clamp_trim(0, 50, 50, false), (0, 50));
    }

    fn memo() -> Memo {
        Memo {
            id: "m".into(),
            name: "Idea".into(),
            note: String::new(),
            duration_ms: 3_000,
            trim_start_ms: 200,
            trim_end_ms: Some(3_000),
            sound: MemoSound::default(),
            export_format: None,
            exported_at: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_trim_to_the_end_follows_the_recording() {
        let update = shape_update(&memo());
        assert_eq!((update.trim_start_ms, update.trim_end_ms), (Some(200), Some(None)));
        let update = shape_update(&Memo { trim_end_ms: Some(2_500), ..memo() });
        assert_eq!(update.trim_end_ms, Some(Some(2_500)));
        assert_eq!(update.name, None);
    }

    #[test]
    fn built_in_presets_are_named_in_the_singers_language() {
        let preset = |id: &str, built_in: bool| MemoPreset {
            id: id.into(),
            name: "Warm".into(),
            sound: MemoSound::default(),
            built_in,
            created_at: 0,
            updated_at: 0,
        };
        let id = Translator::new(Language::Id);
        assert_eq!(preset_name(&preset("memo-preset-warm", true), id), "Hangat");
        assert_eq!(preset_name(&preset("mine", false), id), "Warm");
    }
}
