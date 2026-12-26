//! The Neon Night primitives (DESIGN.md §4), as the Nuxt components drew
//! them: the same Tailwind classes, from the same tokens.

use akapela_core::i18n::ErrorText;
use dioxus::prelude::*;

use crate::device::use_t;
pub use crate::icons::IconName;

/// A Lucide icon, stroked in the current text colour.
#[component]
pub fn Icon(name: IconName, #[props(default = "size-4".to_string())] class: String) -> Element {
    rsx! {
        svg {
            class: "{class}",
            xmlns: "http://www.w3.org/2000/svg",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            dangerous_inner_html: name.markup(),
        }
    }
}

/// The logo, as the brand file draws it.
#[component]
pub fn Logo(#[props(default = "size-8 rounded-[8px] shadow-glow".to_string())] class: String) -> Element {
    rsx! { span { class: "inline-block shrink-0 overflow-hidden {class} [&>svg]:size-full", dangerous_inner_html: LOGO } }
}

const LOGO: &str = include_str!("../assets/logo.svg");

/// How far along its track a range input's thumb sits, as a CSS percentage,
/// which the neon slider fills its gradient up to. A collapsed or inverted
/// range reads as empty rather than dividing by zero.
// The Web App has no sliders until its Sing screen comes.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn range_fill_percent(value: f64, min: f64, max: f64) -> String {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() || max <= min {
        return "0%".into();
    }
    let fraction = ((value - min) / (max - min)).clamp(0.0, 1.0);
    let percent = (fraction * 10000.0).round() / 100.0;
    format!("{percent}%")
}

/// The one primary action of a view: lime, glowing.
#[component]
pub fn PrimaryButton(
    onclick: EventHandler<MouseEvent>,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "inline-flex h-12 items-center justify-center gap-2 rounded-pill bg-accent px-6 text-sm font-bold text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60 {class}",
            disabled,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

/// A secondary action: quiet, on the surface.
#[component]
pub fn SecondaryButton(
    onclick: EventHandler<MouseEvent>,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "inline-flex h-10 items-center justify-center gap-2 rounded-pill bg-surface-mid px-5 text-sm font-bold text-text transition hover:bg-card disabled:opacity-60 {class}",
            disabled,
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

/// A round transport button: play, pause, skip.
#[component]
pub fn RoundButton(
    label: String,
    icon: IconName,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] disabled: bool,
    #[props(default = "size-14".to_string())] size: String,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "flex {size} shrink-0 items-center justify-center rounded-full p-0 bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:opacity-60",
            "aria-label": "{label}",
            disabled,
            onclick: move |event| onclick.call(event),
            Icon { name: icon, class: "size-6" }
        }
    }
}

/// The neon slider: a thin track filled with the gradient up to a white, lime-ringed thumb.
#[component]
pub fn NeonRange(
    value: f64,
    min: f64,
    max: f64,
    #[props(default = 1.0)] step: f64,
    label: String,
    oninput: EventHandler<f64>,
    #[props(default)] id: String,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    let fill = range_fill_percent(value, min, max);
    rsx! {
        input {
            r#type: "range",
            id: "{id}",
            class: "range-neon h-[18px] w-full {class}",
            style: "--range-fill: {fill}",
            min: "{min}",
            max: "{max}",
            step: "{step}",
            value: "{value}",
            disabled,
            "aria-label": "{label}",
            oninput: move |event| {
                if let Ok(value) = event.value().parse::<f64>() {
                    oninput.call(value);
                }
            },
        }
    }
}

/// A vertical fader, for the Mixing desk.
#[component]
pub fn Fader(
    value: f64,
    min: f64,
    max: f64,
    #[props(default = 1.0)] step: f64,
    label: String,
    oninput: EventHandler<f64>,
    #[props(default)] disabled: bool,
) -> Element {
    let fill = range_fill_percent(value, min, max);
    rsx! {
        input {
            r#type: "range",
            class: "range-fader h-40",
            style: "--range-fill: {fill}",
            min: "{min}",
            max: "{max}",
            step: "{step}",
            value: "{value}",
            disabled,
            "aria-label": "{label}",
            oninput: move |event| {
                if let Ok(value) = event.value().parse::<f64>() {
                    oninput.call(value);
                }
            },
        }
    }
}

/// The record button: a big rec-red circle. While recording, the mic level
/// (0 to 1) runs around it as a conic ring.
#[component]
pub fn RecordButton(
    recording: bool,
    level: f64,
    label: String,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] disabled: bool,
) -> Element {
    let degrees = (level.clamp(0.0, 1.0) * 360.0).round();
    let ring = if recording {
        format!("conic-gradient(var(--color-accent) {degrees}deg, var(--color-surface-mid) 0)")
    } else {
        "conic-gradient(var(--color-surface-mid) 0, var(--color-surface-mid) 0)".to_string()
    };
    rsx! {
        button {
            r#type: "button",
            class: "relative flex size-24 shrink-0 items-center justify-center rounded-full p-1.5 transition disabled:opacity-60",
            style: "background: {ring}",
            "aria-label": "{label}",
            "aria-pressed": "{recording}",
            disabled,
            onclick: move |event| onclick.call(event),
            span {
                class: "flex size-full items-center justify-center rounded-full bg-rec text-white",
                if recording {
                    span { class: "size-7 rounded-md bg-white" }
                } else {
                    Icon { name: IconName::Mic, class: "size-8" }
                }
            }
        }
    }
}

/// A poster: full-bleed cover, the title and artist on a dark gradient at
/// the bottom, the actions on hover, and the round lime action always shown.
#[component]
pub fn PosterCard(
    title: String,
    artist: Option<String>,
    cover: Option<String>,
    onopen: EventHandler<MouseEvent>,
    #[props(default)] actions: Option<Element>,
    #[props(default)] corner: Option<Element>,
) -> Element {
    let initial = title.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    rsx! {
        article { class: "group relative aspect-square overflow-hidden rounded-2xl bg-card shadow-[var(--shadow-medium)]",
            button { r#type: "button", class: "absolute inset-0 text-left", "aria-label": "{title}", onclick: move |event| onopen.call(event),
                if let Some(cover) = &cover {
                    img { class: "size-full object-cover", src: "{cover}", alt: "" }
                } else {
                    span { class: "flex size-full items-center justify-center bg-surface-mid text-6xl font-black text-text-muted", "{initial}" }
                }
                span { class: "absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/85 via-black/40 to-transparent p-3 pt-10",
                    span { class: "block truncate text-sm font-extrabold text-white", "{title}" }
                    if let Some(artist) = &artist {
                        span { class: "block truncate text-xs font-semibold text-white/70", "{artist}" }
                    }
                }
            }
            div { class: "absolute right-2 top-2 flex gap-1 opacity-0 transition group-hover:opacity-100 group-focus-within:opacity-100", {actions.unwrap_or_else(|| rsx! {})} }
            div { class: "absolute bottom-3 right-3", {corner.unwrap_or_else(|| rsx! {})} }
        }
    }
}

/// A question before something that can't be undone.
#[component]
pub fn ConfirmDialog(
    open: bool,
    title: String,
    message: String,
    #[props(default)] confirm_label: Option<String>,
    #[props(default)] busy: bool,
    onconfirm: EventHandler<()>,
    oncancel: EventHandler<()>,
) -> Element {
    let t = use_t();
    if !open {
        return rsx! {};
    }
    let confirm = confirm_label.unwrap_or_else(|| t.t("common.confirm"));
    rsx! {
        div {
            class: "fixed inset-0 z-40 flex items-end justify-center bg-black/70 p-4 sm:items-center",
            role: "presentation",
            onclick: move |_| oncancel.call(()),
            onkeydown: move |event| if event.key() == Key::Escape { oncancel.call(()) },
            div {
                class: "w-full max-w-sm rounded-[20px] bg-card p-6 shadow-[var(--shadow-heavy)]",
                role: "alertdialog",
                "aria-modal": "true",
                "aria-label": "{title}",
                onclick: move |event| event.stop_propagation(),
                h2 { class: "text-lg font-semibold leading-[1.3]", "{title}" }
                p { class: "mt-2 text-sm text-text-muted", "{message}" }
                div { class: "mt-6 flex justify-end gap-2",
                    button {
                        r#type: "button",
                        class: "rounded-pill px-5 py-3 text-sm font-bold text-text-muted transition hover:text-text",
                        autofocus: true,
                        onclick: move |_| oncancel.call(()),
                        {t.t("common.cancel")}
                    }
                    button {
                        r#type: "button",
                        class: "rounded-pill bg-text px-6 py-3 text-sm font-bold text-ground transition hover:brightness-90 disabled:opacity-60",
                        disabled: busy,
                        onclick: move |_| onconfirm.call(()),
                        "{confirm}"
                    }
                }
            }
        }
    }
}

/// One failure, in the singer's Language, with the raw text under Details
/// when there is any: collapsed, but never hidden (ADR 0014).
#[component]
pub fn ErrorMessage(error: Option<ErrorText>) -> Element {
    let t = use_t();
    let Some(error) = error else { return rsx! {} };
    rsx! {
        div { class: "text-sm text-negative", role: "alert",
            p { "{error.message}" }
            if let Some(details) = &error.details {
                details { class: "mt-1 text-text-muted",
                    summary { class: "cursor-pointer select-none text-xs font-bold", {t.t("errors.details")} }
                    pre { class: "mt-1 whitespace-pre-wrap break-words font-mono text-xs", "{details}" }
                }
            }
        }
    }
}

/// A filter or choice chip; lime when on.
#[component]
pub fn Chip(active: bool, onclick: EventHandler<MouseEvent>, children: Element) -> Element {
    let look = if active { "bg-accent text-accent-ink" } else { "bg-surface-mid text-text hover:bg-card" };
    rsx! {
        button {
            r#type: "button",
            class: "inline-flex h-9 items-center gap-1.5 rounded-pill px-4 text-sm font-bold transition {look}",
            "aria-pressed": "{active}",
            onclick: move |event| onclick.call(event),
            {children}
        }
    }
}

/// The small violet word above a title; the one place for capitals.
#[component]
pub fn Eyebrow(children: Element) -> Element {
    rsx! { p { class: "text-xs font-bold uppercase tracking-[1.4px] text-violet", {children} } }
}

/// A panel: a raised surface, no border.
#[component]
pub fn Panel(#[props(default)] class: String, children: Element) -> Element {
    rsx! { section { class: "rounded-[20px] bg-surface p-5 {class}", {children} } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fill_follows_the_thumb() {
        assert_eq!(range_fill_percent(50.0, 0.0, 100.0), "50%");
        assert_eq!(range_fill_percent(100.0, 50.0, 150.0), "50%");
        assert_eq!(range_fill_percent(-5.0, -12.0, 12.0), "29.17%");
        assert_eq!(range_fill_percent(200.0, 0.0, 100.0), "100%");
        assert_eq!(range_fill_percent(-1.0, 0.0, 100.0), "0%");
        assert_eq!(range_fill_percent(1.0, 5.0, 5.0), "0%");
        assert_eq!(range_fill_percent(f64::NAN, 0.0, 1.0), "0%");
    }
}
