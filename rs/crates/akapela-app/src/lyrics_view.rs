//! The Lyrics on the Sing screen, following the song, and the Lyrics Offset
//! control that lines them up with the Backing Track.
//!
//! Scrolling moves the list's own box, never the page: the box and the line
//! are measured, and the box is scrolled so the line sits in its middle.

use std::rc::Rc;
use std::time::Duration;

use akapela_core::format::format_lyrics_offset;
use akapela_core::{
    LYRICS_OFFSET_MAX_MS, LYRICS_OFFSET_MIN_MS, Lyrics, LyricsKind, current_line_index, nudge_lyrics_offset,
    plain_scroll_fraction,
};
use dioxus::html::geometry::PixelsVector2D;
use dioxus::prelude::*;

use crate::device::use_t;
use crate::icons::IconName;
use crate::ui::Icon;

/// Long enough to read ahead a couple of lines, short enough not to feel abandoned.
const MANUAL_SCROLL_PAUSE: Duration = Duration::from_secs(4);

/// Scrolls `scroller` so `line` sits in its middle.
pub async fn center_line(scroller: &MountedData, line: &MountedData, smooth: bool) {
    let (Ok(box_rect), Ok(line_rect), Ok(offset)) =
        (scroller.get_client_rect().await, line.get_client_rect().await, scroller.get_scroll_offset().await)
    else {
        return;
    };
    let top = line_rect.origin.y - box_rect.origin.y + offset.y - (box_rect.size.height - line_rect.size.height) / 2.0;
    let behavior = if smooth { ScrollBehavior::Smooth } else { ScrollBehavior::Instant };
    let _ = scroller.scroll(PixelsVector2D::new(offset.x, top.max(0.0)), behavior).await;
}

/// Scrolls `scroller` to `fraction` of the way down what it can scroll through.
async fn scroll_to_fraction(scroller: &MountedData, fraction: f64) {
    let (Ok(rect), Ok(size), Ok(offset)) =
        (scroller.get_client_rect().await, scroller.get_scroll_size().await, scroller.get_scroll_offset().await)
    else {
        return;
    };
    let top = fraction * (size.height - rect.size.height).max(0.0);
    let _ = scroller.scroll(PixelsVector2D::new(offset.x, top), ScrollBehavior::Instant).await;
}

/// The song position a Synced line starts at, offset included; `None` on Plain Lyrics.
pub fn line_start_ms(at_ms: Option<i64>, offset_ms: i64) -> Option<i64> {
    at_ms.map(|at| at + offset_ms)
}

/// The Lyrics filling the Sing screen. Synced Lyrics centre the current line
/// and a tap on a line seeks there; Plain Lyrics, with no timings of their
/// own, scroll in proportion to how much of the song has played. Scrolling
/// by hand wins for a few seconds, so the singer can glance ahead.
#[component]
pub fn LyricsView(
    lyrics: Lyrics,
    position_ms: i64,
    duration_ms: i64,
    offset_ms: i64,
    onseek: EventHandler<i64>,
) -> Element {
    let t = use_t();
    let mut scroller = use_signal(|| None::<Rc<MountedData>>);
    let mut lines = use_signal(Vec::<Option<Rc<MountedData>>>::new);
    // Half the box, so the first and last lines can sit in the middle too.
    let mut pad = use_signal(|| 0.0f64);
    let mut paused = use_signal(|| 0u32);
    let mut manual = use_signal(|| false);

    let kind = lyrics.kind;
    let current = current_line_index(kind, &lyrics.lines, position_ms as f64, offset_ms, duration_ms as f64);
    let plain_fraction = plain_scroll_fraction(position_ms as f64, offset_ms, duration_ms as f64);

    // Synced Lyrics move a line at a time.
    use_effect(use_reactive!(|current| {
        if kind != LyricsKind::Synced || *manual.peek() {
            return;
        }
        let line = current.and_then(|index| lines.peek().get(index).cloned().flatten());
        if let (Some(scroller), Some(line)) = (scroller.peek().clone(), line) {
            spawn(async move { center_line(&scroller, &line, true).await });
        }
    }));
    // Plain Lyrics creep with the position, a thousandth at a time.
    let creep = (plain_fraction * 1000.0).round() as i64;
    use_effect(use_reactive!(|creep| {
        if kind != LyricsKind::Plain || *manual.peek() {
            return;
        }
        if let Some(scroller) = scroller.peek().clone() {
            spawn(async move { scroll_to_fraction(&scroller, creep as f64 / 1000.0).await });
        }
    }));

    let mut pause_auto_scroll = move || {
        manual.set(true);
        paused += 1;
        let asked = *paused.peek();
        spawn(async move {
            crate::timer::sleep(MANUAL_SCROLL_PAUSE).await;
            if *paused.peek() == asked {
                manual.set(false);
            }
        });
    };

    let count = lyrics.lines.len();
    rsx! {
        div {
            class: "h-full overflow-y-auto overscroll-contain px-5 [scrollbar-width:none] sm:px-8 [&::-webkit-scrollbar]:hidden",
            tabindex: "0",
            "aria-label": t.t("lyricsPanel.heading"),
            onmounted: move |event| scroller.set(Some(event.data())),
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size() {
                    pad.set((size.height / 2.0 - 40.0).max(0.0).round());
                }
            },
            onwheel: move |_| pause_auto_scroll(),
            ontouchmove: move |_| pause_auto_scroll(),
            onkeydown: move |event| {
                if matches!(event.key(), Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown) {
                    pause_auto_scroll();
                }
            },
            ol {
                class: "mx-auto flex max-w-4xl flex-col gap-5 sm:gap-7",
                style: "padding-block: {pad}px",
                for (index, line) in lyrics.lines.iter().cloned().enumerate() {
                    li {
                        key: "{index}",
                        onmounted: move |event| {
                            let mut all = lines.write();
                            all.resize(count, None);
                            if let Some(slot) = all.get_mut(index) {
                                *slot = Some(event.data());
                            }
                        },
                        // Every line keeps one size and weight, so the current
                        // one changing cannot reflow the column mid-song;
                        // brightness alone carries the emphasis. These are the
                        // largest type in the app: the Lyrics are the content.
                        {
                            let here = current == Some(index);
                            let tone = if here { "text-text" } else { "text-text/30" };
                            let blank = if line.text.is_empty() { "h-3" } else { "" };
                            let look = format!("w-full text-center text-3xl font-extrabold leading-tight tracking-tight transition-colors duration-300 sm:text-4xl lg:text-5xl {tone} {blank}");
                            match line_start_ms(line.at_ms, offset_ms) {
                                Some(start) => rsx! {
                                    button {
                                        r#type: "button",
                                        class: if here { "{look} cursor-pointer" } else { "{look} cursor-pointer hover:text-text/60" },
                                        "aria-current": if here { "true" },
                                        onclick: move |_| onseek.call(start),
                                        "{line.text}"
                                    }
                                },
                                None => rsx! {
                                    p { class: "{look}", "aria-current": if here { "true" }, "{line.text}" }
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}

/// How long a press waits before it repeats, and how often it then repeats.
const HOLD_DELAY: Duration = Duration::from_millis(350);
const HOLD_TICK: Duration = Duration::from_millis(60);

/// Tenths of a second per repeat, ramping up the longer the button is held.
pub fn hold_step(held: Duration) -> i64 {
    match held.as_millis() {
        0..1000 => 1,
        1000..2500 => 5,
        _ => 10,
    }
}

/// Nudges the Lyrics Offset by a tenth of a second either way, or resets it.
/// A tap moves exactly a tenth; holding repeats and speeds up, so a
/// ten-second intro is a beat of holding rather than a hundred taps. Each
/// nudge counts from what this control last sent, so quick taps add up.
#[component]
pub fn LyricsOffsetControl(offset_ms: i64, onchange: EventHandler<i64>) -> Element {
    let t = use_t();
    let mut shown = use_signal(|| offset_ms);
    use_effect(use_reactive!(|offset_ms| shown.set(offset_ms)));
    // Each press, and each release, is a new generation; a repeat from an older one stops.
    let mut press = use_signal(|| 0u32);
    let mut fired = use_signal(|| false);

    let mut set = move |next: i64| {
        if next == *shown.peek() {
            return false;
        }
        shown.set(next);
        onchange.call(next);
        true
    };
    let mut start_hold = move |direction: i64| {
        press += 1;
        let this = *press.peek();
        spawn(async move {
            crate::timer::sleep(HOLD_DELAY).await;
            let mut held = HOLD_DELAY;
            while *press.peek() == this {
                fired.set(true);
                let next = nudge_lyrics_offset(*shown.peek(), direction * hold_step(held));
                if !set(next) {
                    break;
                }
                crate::timer::sleep(HOLD_TICK).await;
                held += HOLD_TICK;
            }
        });
    };
    let mut stop_hold = move || press += 1;
    let mut tap = move |direction: i64| {
        if *fired.peek() {
            fired.set(false);
            return;
        }
        set(nudge_lyrics_offset(*shown.peek(), direction));
    };

    let button = "flex size-9 items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text disabled:opacity-40";
    rsx! {
        div { class: "flex items-center gap-1 rounded-pill bg-surface-mid/80 p-1 backdrop-blur",
            button {
                r#type: "button",
                class: button,
                disabled: shown() <= LYRICS_OFFSET_MIN_MS,
                "aria-label": t.t("lyricsOffset.earlier"),
                onclick: move |_| tap(-1),
                onpointerdown: move |_| start_hold(-1),
                onpointerup: move |_| stop_hold(),
                onpointerleave: move |_| stop_hold(),
                onpointercancel: move |_| stop_hold(),
                Icon { name: IconName::Minus, class: "size-4" }
            }
            p { class: "min-w-20 text-center text-xs font-bold tabular-nums text-text",
                span { class: "sr-only", "{t.t(\"lyricsOffset.label\")} " }
                {format_lyrics_offset(shown(), t.language)}
            }
            button {
                r#type: "button",
                class: button,
                disabled: shown() >= LYRICS_OFFSET_MAX_MS,
                "aria-label": t.t("lyricsOffset.later"),
                onclick: move |_| tap(1),
                onpointerdown: move |_| start_hold(1),
                onpointerup: move |_| stop_hold(),
                onpointerleave: move |_| stop_hold(),
                onpointercancel: move |_| stop_hold(),
                Icon { name: IconName::Plus, class: "size-4" }
            }
            if shown() != 0 {
                button {
                    r#type: "button",
                    class: button,
                    "aria-label": t.t("lyricsOffset.reset"),
                    onclick: move |_| { set(0); },
                    Icon { name: IconName::RotateCcw, class: "size-4" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_speeds_up_the_longer_it_goes() {
        assert_eq!(hold_step(Duration::from_millis(350)), 1);
        assert_eq!(hold_step(Duration::from_millis(1200)), 5);
        assert_eq!(hold_step(Duration::from_secs(3)), 10);
    }

    #[test]
    fn a_synced_line_seeks_to_its_time_with_the_offset_and_a_plain_one_cannot() {
        assert_eq!(line_start_ms(Some(12_340), 0), Some(12_340));
        assert_eq!(line_start_ms(Some(12_340), 2_000), Some(14_340));
        assert_eq!(line_start_ms(None, 2_000), None);
    }
}
