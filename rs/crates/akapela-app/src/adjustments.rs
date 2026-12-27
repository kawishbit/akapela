//! The Mixing desk: Pitch and Tempo as big readouts with fine steps, the
//! effects as vertical faders, and the Presets above them.

use akapela_core::format::{format_lowpass_hz, format_pitch, format_reverb_amount, format_tempo};
use akapela_core::i18n::{ErrorText, Param};
use akapela_core::{
    Adjustments, Backend, LOWPASS_HZ_MAX, LOWPASS_HZ_MIN, PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN,
    PRESET_NAME_MAX_LENGTH, PresetCreate, REVERB_AMOUNT_MAX, REVERB_AMOUNT_MIN, TEMPO_PERCENT_MAX, TEMPO_PERCENT_MIN,
    clamp_typed, parse_typed_number,
};
use dioxus::prelude::*;

use crate::AppBackend;
use crate::device::use_t;
use crate::icons::IconName;
use crate::ui::{ErrorMessage, Icon, range_fill_percent};

/// Slider steps for the low-pass, mapped log-scaled onto its Hz range so the
/// low end, where the ear is sensitive, gets more of the travel.
const LOWPASS_SLIDER_MAX: f64 = 1000.0;

fn lowpass_slider_value(hz: i32) -> f64 {
    let (min, max) = ((LOWPASS_HZ_MIN as f64).ln(), (LOWPASS_HZ_MAX as f64).ln());
    (((hz as f64).ln() - min) / (max - min) * LOWPASS_SLIDER_MAX).round()
}

fn lowpass_from_slider(value: f64) -> f64 {
    let (min, max) = ((LOWPASS_HZ_MIN as f64).ln(), (LOWPASS_HZ_MAX as f64).ln());
    (min + value / LOWPASS_SLIDER_MAX * (max - min)).exp()
}

/// A whole number held inside a range, as every control on the desk sets.
fn held(value: f64, min: i64, max: i64) -> i32 {
    (value.round() as i64).clamp(min, max) as i32
}

/// Whether Reset has anything to do. The Effects Target is not on the desk.
fn is_default(adjustments: &Adjustments) -> bool {
    Adjustments { effects_target: Default::default(), ..*adjustments }
        == Adjustments { effects_target: Default::default(), ..Adjustments::default() }
}

#[component]
pub fn AdjustmentsPanel(
    adjustments: Adjustments,
    onchange: EventHandler<Adjustments>,
    /// The Track's Stem Levels, when it has Stems, beside the effects.
    #[props(default)]
    faders: Option<Element>,
) -> Element {
    let t = use_t();
    let a = adjustments;
    let change = move |next: Adjustments| {
        if next != a {
            onchange.call(next)
        }
    };
    let set_pitch =
        move |v: f64| change(Adjustments { pitch_semitones: held(v, PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX), ..a });
    let set_tempo =
        move |v: f64| change(Adjustments { tempo_percent: held(v, TEMPO_PERCENT_MIN, TEMPO_PERCENT_MAX), ..a });
    let set_reverb =
        move |v: f64| change(Adjustments { reverb_amount: held(v, REVERB_AMOUNT_MIN, REVERB_AMOUNT_MAX), ..a });
    let set_lowpass = move |v: f64| change(Adjustments { lowpass_hz: held(v, LOWPASS_HZ_MIN, LOWPASS_HZ_MAX), ..a });

    // The pitch actually heard: the setting, or whatever the tempo implies when linked.
    let heard = a.effective_pitch_semitones();
    let pitch_text = format_pitch(heard, t.language);
    let tempo_text = format_tempo(a.tempo_percent as i64);
    let reverb_text = format_reverb_amount(a.reverb_amount as i64);
    let lowpass_text = format_lowpass_hz(a.lowpass_hz as i64, &t.t("adjustments.lowpassOff"), t.language);
    let step = "flex size-10 shrink-0 items-center justify-center rounded-full bg-surface text-text transition hover:bg-ground disabled:text-text-muted disabled:hover:bg-surface";
    let has_faders = faders.is_some();

    rsx! {
        section { class: "rounded-[18px] bg-surface p-5", "aria-label": t.t("adjustments.heading"),
            div { class: "flex flex-wrap items-center justify-between gap-3",
                h2 { class: "text-[17px] font-extrabold tracking-tight", {t.t("adjustments.heading")} }
                PresetRow { adjustments: a, onapply: change }
            }

            // One row, like a desk: the two big readouts, a rule, then the faders.
            div { class: "mt-4 grid items-stretch gap-[18px] xl:grid-cols-[minmax(0,1fr)_1px_auto]",
                div { class: "flex flex-col gap-3",
                    div { class: "grid h-full gap-[18px] sm:grid-cols-2",
                        div { class: "flex flex-col items-center justify-between gap-2 rounded-[14px] bg-card p-3.5",
                            label { r#for: "adjust-pitch", class: "text-sm font-bold text-text-muted", {t.t("adjustments.pitch")} }
                            EditableValue {
                                class: if a.linked { "text-5xl font-black tracking-tight text-text-muted" } else { "text-5xl font-black tracking-tight text-text" },
                                text: pitch_text.clone(),
                                value: a.pitch_semitones as f64,
                                min: PITCH_SEMITONES_MIN as f64,
                                max: PITCH_SEMITONES_MAX as f64,
                                unit: "st",
                                name: t.t("adjustments.pitch"),
                                disabled: a.linked,
                                oncommit: set_pitch,
                            }
                            div { class: "flex w-full items-center gap-2",
                                button {
                                    r#type: "button",
                                    class: step,
                                    disabled: a.linked || a.pitch_semitones as i64 <= PITCH_SEMITONES_MIN,
                                    "aria-label": t.t("adjustments.lowerPitch"),
                                    onclick: move |_| set_pitch(a.pitch_semitones as f64 - 1.0),
                                    Icon { name: IconName::Minus, class: "size-4" }
                                }
                                input {
                                    id: "adjust-pitch",
                                    r#type: "range",
                                    class: "range-neon h-10 min-w-0 flex-1 cursor-pointer disabled:cursor-default disabled:opacity-50",
                                    style: "--range-fill: {range_fill_percent(heard.round(), PITCH_SEMITONES_MIN as f64, PITCH_SEMITONES_MAX as f64)}",
                                    min: "{PITCH_SEMITONES_MIN}",
                                    max: "{PITCH_SEMITONES_MAX}",
                                    step: "1",
                                    value: "{heard.round()}",
                                    disabled: a.linked,
                                    "aria-label": t.t("adjustments.pitchSlider"),
                                    "aria-valuetext": "{pitch_text}",
                                    oninput: move |event| if let Ok(v) = event.value().parse() { set_pitch(v) },
                                }
                                button {
                                    r#type: "button",
                                    class: step,
                                    disabled: a.linked || a.pitch_semitones as i64 >= PITCH_SEMITONES_MAX,
                                    "aria-label": t.t("adjustments.raisePitch"),
                                    onclick: move |_| set_pitch(a.pitch_semitones as f64 + 1.0),
                                    Icon { name: IconName::Plus, class: "size-4" }
                                }
                            }
                            if a.linked {
                                p { class: "-mt-1 text-xs text-text-muted", {t.t("adjustments.followingTempo")} }
                            }
                        }

                        div { class: "flex flex-col items-center justify-between gap-2 rounded-[14px] bg-card p-3.5",
                            label { r#for: "adjust-tempo", class: "text-sm font-bold text-text-muted", {t.t("adjustments.tempo")} }
                            EditableValue {
                                class: "text-5xl font-black tracking-tight",
                                text: tempo_text.clone(),
                                value: a.tempo_percent as f64,
                                min: TEMPO_PERCENT_MIN as f64,
                                max: TEMPO_PERCENT_MAX as f64,
                                unit: "%",
                                name: t.t("adjustments.tempo"),
                                oncommit: set_tempo,
                            }
                            div { class: "flex w-full items-center gap-2",
                                button {
                                    r#type: "button",
                                    class: step,
                                    disabled: a.tempo_percent as i64 <= TEMPO_PERCENT_MIN,
                                    "aria-label": t.t("adjustments.slower"),
                                    onclick: move |_| set_tempo(a.tempo_percent as f64 - 1.0),
                                    Icon { name: IconName::Minus, class: "size-4" }
                                }
                                input {
                                    id: "adjust-tempo",
                                    r#type: "range",
                                    class: "range-neon h-10 min-w-0 flex-1 cursor-pointer",
                                    style: "--range-fill: {range_fill_percent(a.tempo_percent as f64, TEMPO_PERCENT_MIN as f64, TEMPO_PERCENT_MAX as f64)}",
                                    min: "{TEMPO_PERCENT_MIN}",
                                    max: "{TEMPO_PERCENT_MAX}",
                                    step: "1",
                                    value: "{a.tempo_percent}",
                                    "aria-label": t.t("adjustments.tempoSlider"),
                                    "aria-valuetext": "{tempo_text}",
                                    oninput: move |event| if let Ok(v) = event.value().parse() { set_tempo(v) },
                                }
                                button {
                                    r#type: "button",
                                    class: step,
                                    disabled: a.tempo_percent as i64 >= TEMPO_PERCENT_MAX,
                                    "aria-label": t.t("adjustments.faster"),
                                    onclick: move |_| set_tempo(a.tempo_percent as f64 + 1.0),
                                    Icon { name: IconName::Plus, class: "size-4" }
                                }
                            }
                        }
                    }
                }

                span { class: "hidden bg-border xl:block", "aria-hidden": "true" }
                // The faders: the Track's Stem Levels when it has Stems, then the effects.
                div { class: "flex items-stretch justify-center gap-2 overflow-x-auto rounded-[14px] bg-card p-3 xl:justify-start xl:rounded-none xl:bg-transparent xl:p-0",
                    {faders.unwrap_or_else(|| rsx! {})}
                    if has_faders {
                        div { class: "mx-1 w-px shrink-0 bg-border", "aria-hidden": "true" }
                    }
                    div { class: "flex w-[4.5rem] flex-col items-center gap-2 text-center",
                        input {
                            id: "adjust-reverb",
                            r#type: "range",
                            class: "range-fader h-36 cursor-pointer",
                            style: "--range-fill: {range_fill_percent(a.reverb_amount as f64, REVERB_AMOUNT_MIN as f64, REVERB_AMOUNT_MAX as f64)}",
                            min: "{REVERB_AMOUNT_MIN}",
                            max: "{REVERB_AMOUNT_MAX}",
                            step: "1",
                            value: "{a.reverb_amount}",
                            "aria-label": t.t("adjustments.reverbSlider"),
                            "aria-valuetext": "{reverb_text}",
                            oninput: move |event| if let Ok(v) = event.value().parse() { set_reverb(v) },
                        }
                        EditableValue {
                            class: "text-sm font-extrabold",
                            text: reverb_text.clone(),
                            value: a.reverb_amount as f64,
                            min: REVERB_AMOUNT_MIN as f64,
                            max: REVERB_AMOUNT_MAX as f64,
                            unit: "%",
                            name: t.t("adjustments.reverb"),
                            oncommit: set_reverb,
                        }
                        label { r#for: "adjust-reverb", class: "text-xs font-bold leading-tight text-text-soft", {t.t("adjustments.reverb")} }
                    }
                    div { class: "flex w-[4.5rem] flex-col items-center gap-2 text-center",
                        input {
                            id: "adjust-lowpass",
                            r#type: "range",
                            class: "range-fader h-36 cursor-pointer",
                            style: "--range-fill: {range_fill_percent(lowpass_slider_value(a.lowpass_hz), 0.0, LOWPASS_SLIDER_MAX)}",
                            min: "0",
                            max: "{LOWPASS_SLIDER_MAX}",
                            step: "1",
                            value: "{lowpass_slider_value(a.lowpass_hz)}",
                            "aria-label": t.t("adjustments.lowpassSlider"),
                            "aria-valuetext": "{lowpass_text}",
                            oninput: move |event| if let Ok(v) = event.value().parse() { set_lowpass(lowpass_from_slider(v)) },
                        }
                        EditableValue {
                            class: "whitespace-nowrap text-sm font-extrabold",
                            text: lowpass_text.clone(),
                            value: a.lowpass_hz as f64,
                            min: LOWPASS_HZ_MIN as f64,
                            max: LOWPASS_HZ_MAX as f64,
                            unit: "Hz",
                            name: t.t("adjustments.lowpass"),
                            oncommit: set_lowpass,
                        }
                        label { r#for: "adjust-lowpass", class: "text-xs font-bold leading-tight text-text-soft", {t.t("adjustments.lowpass")} }
                    }
                }
            }
        }
    }
}

/// The Presets, the link toggle, Save as and Reset.
#[component]
fn PresetRow(adjustments: Adjustments, onapply: EventHandler<Adjustments>) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let mut asked = use_signal(|| 0u32);
    let presets = use_resource({
        let backend = backend.clone();
        move || {
            asked();
            let backend = backend.clone();
            async move { backend.presets().await }
        }
    });
    let mut saving_as = use_signal(|| false);
    let mut name = use_signal(String::new);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<ErrorText>);
    let list = presets.read().as_ref().and_then(|answer| answer.as_ref().ok()).cloned().unwrap_or_default();
    let a = adjustments;

    let save = {
        let backend = backend.clone();
        move || {
            let typed = name().trim().to_owned();
            if typed.is_empty() || saving() {
                return;
            }
            let backend = backend.clone();
            saving.set(true);
            error.set(None);
            spawn(async move {
                match backend.create_preset(PresetCreate { name: typed, adjustments: a }).await {
                    Ok(_) => {
                        saving_as.set(false);
                        asked += 1;
                    }
                    Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                }
                saving.set(false);
            });
        }
    };

    rsx! {
        div { class: "flex flex-wrap items-center gap-1.5", role: "group", "aria-label": t.t("adjustments.presets"),
            for preset in list {
                div { key: "{preset.id}", class: "group/pill relative",
                    button {
                        r#type: "button",
                        class: "inline-flex h-9 items-center rounded-pill bg-card px-3.5 text-xs font-bold text-text transition hover:bg-card-alt",
                        onclick: {
                            let preset = preset.clone();
                            move |_| onapply.call(preset.adjustments())
                        },
                        "{preset.name}"
                    }
                    // A saved Preset's delete sits on its corner as a badge, so
                    // every chip keeps the same padding.
                    if !preset.built_in {
                        button {
                            r#type: "button",
                            class: "absolute -right-1.5 -top-1.5 flex size-5 items-center justify-center rounded-full bg-card-alt text-text-muted opacity-0 shadow-[0_0_0_2px_var(--color-surface)] transition before:absolute before:-inset-2 before:content-[''] hover:bg-negative hover:text-white focus-visible:opacity-100 group-hover/pill:opacity-100 group-focus-within/pill:opacity-100 [@media(hover:none)]:opacity-100",
                            "aria-label": t.with("adjustments.deletePreset", &[("name", Param::from(preset.name.as_str()))]),
                            title: t.with("adjustments.deletePreset", &[("name", Param::from(preset.name.as_str()))]),
                            onclick: {
                                let (backend, id) = (backend.clone(), preset.id.clone());
                                move |_| {
                                    let (backend, id) = (backend.clone(), id.clone());
                                    spawn(async move {
                                        match backend.delete_preset(id).await {
                                            Ok(()) => asked += 1,
                                            Err(failure) => error.set(Some(t.describe_error(&failure, None))),
                                        }
                                    });
                                }
                            },
                            Icon { name: IconName::X, class: "size-3" }
                        }
                    }
                }
            }
            button {
                r#type: "button",
                class: if a.linked { "inline-flex h-9 items-center gap-1.5 rounded-pill bg-accent px-3.5 text-xs font-bold text-accent-ink shadow-glow transition hover:brightness-110" } else { "inline-flex h-9 items-center gap-1.5 rounded-pill bg-card px-3.5 text-xs font-bold text-text transition hover:bg-card-alt" },
                "aria-pressed": "{a.linked}",
                onclick: move |_| onapply.call(Adjustments { linked: !a.linked, ..a }),
                Icon { name: if a.linked { IconName::Link2 } else { IconName::Link2Off }, class: "size-3.5" }
                {t.t("adjustments.link")}
            }
            if saving_as() {
                form {
                    class: "flex items-center gap-1.5",
                    onsubmit: {
                        let mut save = save.clone();
                        move |event: FormEvent| {
                            event.prevent_default();
                            save();
                        }
                    },
                    input {
                        r#type: "text",
                        placeholder: t.t("adjustments.presetName"),
                        maxlength: "{PRESET_NAME_MAX_LENGTH}",
                        class: "h-9 w-36 rounded-pill border border-border-light bg-ground px-3 text-xs font-bold text-text outline-none focus:border-text",
                        value: "{name}",
                        oninput: move |event| name.set(event.value()),
                        onkeydown: move |event| if event.key() == Key::Escape { saving_as.set(false) },
                        onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                    }
                    button {
                        r#type: "submit",
                        class: "flex h-9 items-center rounded-pill bg-accent px-3 text-xs font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
                        disabled: saving() || name().trim().is_empty(),
                        if saving() {
                            Icon { name: IconName::LoaderCircle, class: "size-3.5 animate-spin" }
                        } else {
                            span { {t.t("common.save")} }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text",
                        "aria-label": t.t("adjustments.cancelSave"),
                        onclick: move |_| saving_as.set(false),
                        Icon { name: IconName::X, class: "size-4" }
                    }
                }
            } else {
                button {
                    r#type: "button",
                    class: "inline-flex h-9 items-center gap-1.5 rounded-pill border border-dashed border-border-light px-3.5 text-xs font-bold text-text-muted transition hover:border-text hover:text-text",
                    onclick: move |_| {
                        name.set(String::new());
                        saving_as.set(true);
                    },
                    Icon { name: IconName::Plus, class: "size-3.5" }
                    {t.t("adjustments.saveAs")}
                }
            }
            button {
                r#type: "button",
                class: "inline-flex h-9 items-center gap-1.5 rounded-pill px-3 text-xs font-bold text-text-muted transition hover:text-text disabled:opacity-40 disabled:hover:text-text-muted",
                disabled: is_default(&a),
                onclick: move |_| onapply.call(Adjustments { effects_target: a.effects_target, ..Adjustments::default() }),
                Icon { name: IconName::RotateCcw, class: "size-3.5" }
                {t.t("adjustments.reset")}
            }
        }
        if error().is_some() {
            div { class: "mt-3 w-full", ErrorMessage { error: error() } }
        }
    }
}

/// A readout that turns into a text box when clicked, so a value can be
/// typed instead of nudged. Enter or clicking away applies it, held inside
/// the range; Escape leaves it as it was.
#[component]
fn EditableValue(
    class: String,
    /// What the readout shows, formatted.
    text: String,
    /// The number the text box starts with, in the unit typed.
    value: f64,
    min: f64,
    max: f64,
    #[props(default)] unit: String,
    /// The setting's name, for the labels.
    name: String,
    #[props(default)] disabled: bool,
    oncommit: EventHandler<f64>,
) -> Element {
    let t = use_t();
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut commit = move || {
        if !editing() {
            return;
        }
        editing.set(false);
        if let Some(typed) = parse_typed_number(&draft()) {
            oncommit.call(clamp_typed(typed, min, max));
        }
    };
    if editing() {
        let width = draft().chars().count().max(2) + 1;
        return rsx! {
            span { class: "inline-flex items-baseline justify-center {class}",
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    class: "min-w-0 rounded-[0.25em] bg-ground px-[0.15em] text-center tabular-nums outline-none ring-2 ring-accent",
                    style: "width: {width}ch",
                    "aria-label": "{name}",
                    value: "{draft}",
                    oninput: move |event| draft.set(event.value()),
                    onkeydown: move |event| match event.key() {
                        Key::Enter => {
                            event.prevent_default();
                            commit();
                        }
                        Key::Escape => {
                            event.prevent_default();
                            editing.set(false);
                        }
                        _ => {}
                    },
                    onblur: move |_| commit(),
                    onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                }
                if !unit.is_empty() {
                    span { class: "ml-[0.1em]", "{unit}" }
                }
            }
        };
    }
    rsx! {
        button {
            r#type: "button",
            class: "cursor-text rounded-[0.25em] px-[0.15em] tabular-nums transition hover:bg-surface-mid disabled:cursor-default disabled:hover:bg-transparent {class}",
            disabled,
            title: if disabled { None } else { Some(t.t("editableValue.hint")) },
            "aria-label": t.with("editableValue.label", &[("name", Param::from(name.as_str())), ("value", Param::from(text.as_str()))]),
            onclick: move |_| {
                if disabled {
                    return;
                }
                draft.set(format!("{value}"));
                editing.set(true);
            },
            "{text}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lowpass_slider_runs_log_scaled_end_to_end() {
        assert_eq!(lowpass_slider_value(LOWPASS_HZ_MIN as i32), 0.0);
        assert_eq!(lowpass_slider_value(LOWPASS_HZ_MAX as i32), LOWPASS_SLIDER_MAX);
        // The middle of the travel is the geometric middle, 2 kHz, not 10 kHz.
        assert!((lowpass_from_slider(500.0) - 2000.0).abs() < 1.0);
        for hz in [200, 20000] {
            assert_eq!(held(lowpass_from_slider(lowpass_slider_value(hz)), LOWPASS_HZ_MIN, LOWPASS_HZ_MAX), hz, "{hz}");
        }
    }

    #[test]
    fn every_control_holds_whole_numbers_inside_its_range() {
        assert_eq!(held(13.0, PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX), 12);
        assert_eq!(held(-3.4, PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX), -3);
        assert_eq!(held(49.0, TEMPO_PERCENT_MIN, TEMPO_PERCENT_MAX), 50);
    }

    #[test]
    fn reset_has_nothing_to_do_at_the_defaults_whatever_the_effects_target() {
        assert!(is_default(&Adjustments::default()));
        assert!(is_default(&Adjustments {
            effects_target: akapela_core::EffectsTarget::Both,
            ..Adjustments::default()
        }));
        assert!(!is_default(&Adjustments { linked: true, ..Adjustments::default() }));
    }
}
