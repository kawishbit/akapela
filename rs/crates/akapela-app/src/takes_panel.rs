//! The Takes panel on the Track page: every Take, newest first, to open on
//! the Review screen, render as it was saved, or delete, with its Mixes
//! under it.

use akapela_core::i18n::ErrorText;
use akapela_core::{Backend, Take, TakeId, Track, TrackId};
use dioxus::prelude::*;

use crate::dates::{format_date, format_short_date, iso, now_ms};
use crate::device::use_t;
use crate::icons::IconName;
use crate::mix_list::{MIX_POLL, MixList};
use crate::ui::{ConfirmDialog, ErrorMessage, Icon};
use crate::{AppBackend, Screen, clock};

const BARS: usize = 40;

/// The bars of a Take's strip: a height in percent each, and whether the Take
/// covers it. The heights are texture only, fixed by the Take's id so the
/// strip holds still; the lit stretch is the information.
pub fn take_span_bars(start_ms: i64, duration_ms: i64, song_ms: Option<i64>, seed: &str) -> Vec<(f64, bool)> {
    let hash = seed.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit as i32));
    let song = song_ms.filter(|song| *song > 0).map(|song| song as f64);
    let from = song.map_or(0.0, |song| start_ms as f64 / song);
    let to = song.map_or(1.0, |song| (start_ms + duration_ms) as f64 / song);
    (0..BARS)
        .map(|i| {
            let at = (i as f64 + 0.5) / BARS as f64;
            // JavaScript's `%` keeps the sign of the dividend, as `%` does here.
            let height = 22.0 + (i as f64 * 0.7 + (hash % 97) as f64).sin().abs() * 70.0;
            (height, at >= from && at <= to)
        })
        .collect()
}

/// Where in the song a Take sits, as a strip of bars the length of the song.
#[component]
fn TakeSpan(start_ms: i64, duration_ms: i64, song_ms: Option<i64>, seed: String) -> Element {
    let bars = take_span_bars(start_ms, duration_ms, song_ms, &seed);
    rsx! {
        span { class: "flex h-7 min-w-10 flex-1 items-center gap-[2px] overflow-hidden", "aria-hidden": "true",
            for (index, (height, lit)) in bars.into_iter().enumerate() {
                i {
                    key: "{index}",
                    class: if lit { "min-w-px flex-1 rounded-[2px] bg-violet/60" } else { "min-w-px flex-1 rounded-[2px] bg-border" },
                    style: "height: {height}%",
                }
            }
        }
    }
}

#[component]
pub fn TakesPanel(track: Track) -> Element {
    let t = use_t();
    let backend = use_context::<AppBackend>();
    let mut screen = use_context::<Signal<Screen>>();
    let mut takes = use_resource({
        let (backend, id) = (backend.clone(), track.id.clone());
        move || {
            let (backend, id) = (backend.clone(), id.clone());
            async move { backend.takes(id).await }
        }
    });
    let mut pending_delete = use_signal(|| None::<TakeId>);
    let mut deleting = use_signal(|| None::<TakeId>);
    let mut rendering = use_signal(|| None::<TakeId>);
    let mut action_error = use_signal(|| None::<ErrorText>);
    // Bumped when a Mix is asked for here, so that Take's list shows it.
    let mut rendered = use_signal(|| 0u64);

    let list: Vec<Take> = match &*takes.read() {
        Some(Ok(list)) => list.clone(),
        _ => Vec::new(),
    };
    let load_error = match &*takes.read() {
        Some(Err(error)) => Some(t.describe_error(error, None)),
        _ => None,
    };
    let count = list.len();
    let now = now_ms();
    let confirm = {
        let (backend, id) = (backend.clone(), track.id.clone());
        move |_| {
            let Some(take_id) = pending_delete() else { return };
            let (backend, id) = (backend.clone(), id.clone());
            deleting.set(Some(take_id.clone()));
            action_error.set(None);
            spawn(async move {
                match backend.delete_take(id, take_id).await {
                    Ok(()) => {
                        pending_delete.set(None);
                        takes.restart();
                    }
                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                }
                deleting.set(None);
            });
        }
    };

    rsx! {
        section { class: "rounded-[18px] bg-surface p-5",
            h2 { class: "flex items-center justify-between text-[17px] font-extrabold tracking-tight text-text",
                {t.t("takesPanel.heading")}
                if count > 0 {
                    span { class: "text-[13px] font-bold text-text-muted", "{count}" }
                }
            }
            if count == 0 {
                p { class: "mt-3 text-sm text-text-muted", {t.t("takesPanel.empty")} }
            } else {
                ul { class: "mt-2",
                    for (index, take) in list.into_iter().enumerate() {
                        li { key: "{take.id}", class: "border-t border-border py-2.5 first:border-t-0",
                            div { class: "flex items-center gap-3",
                                button {
                                    r#type: "button",
                                    class: "flex size-9 shrink-0 items-center justify-center rounded-full bg-card text-text transition hover:bg-card-alt",
                                    "aria-label": t.with("takesPanel.open", &[("number", (count - index).into())]),
                                    onclick: {
                                        let (id, take_id) = (track.id.clone(), take.id.clone());
                                        move |_| screen.set(Screen::Review(id.clone(), take_id.clone()))
                                    },
                                    Icon { name: IconName::Play, class: "size-3.5 translate-x-px fill-current" }
                                }
                                button {
                                    r#type: "button",
                                    class: "min-w-0 shrink-0 rounded-[6px] text-left outline-none focus-visible:ring-2 focus-visible:ring-text",
                                    onclick: {
                                        let (id, take_id) = (track.id.clone(), take.id.clone());
                                        move |_| screen.set(Screen::Review(id.clone(), take_id.clone()))
                                    },
                                    p { class: "truncate text-sm font-bold",
                                        {t.with("takesPanel.name", &[("number", (count - index).into())])}
                                    }
                                    p { class: "truncate text-xs text-text-muted",
                                        time { datetime: iso(take.created_at), title: format_date(take.created_at, &t),
                                            {format_short_date(take.created_at, now, &t)}
                                        }
                                        " · {clock(take.duration_ms)}"
                                    }
                                }
                                TakeSpan {
                                    start_ms: take.start_position_ms,
                                    duration_ms: take.duration_ms,
                                    song_ms: track.duration_ms,
                                    seed: take.id.0.clone(),
                                }
                                button {
                                    r#type: "button",
                                    class: "flex size-8 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-card hover:text-text disabled:opacity-60",
                                    disabled: rendering() == Some(take.id.clone()),
                                    "aria-label": t.with("takesPanel.renderLabel", &[("date", format_date(take.created_at, &t).into())]),
                                    title: t.t("takesPanel.render"),
                                    onclick: {
                                        let (backend, id, take) = (backend.clone(), track.id.clone(), take.clone());
                                        move |_| {
                                            let (backend, id, take) = (backend.clone(), id.clone(), take.clone());
                                            rendering.set(Some(take.id.clone()));
                                            action_error.set(None);
                                            spawn(async move {
                                                match backend.request_mix(id, take.id.clone(), take.mix_request(false)).await {
                                                    Ok(_) => *rendered.write() += 1,
                                                    Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                                                }
                                                rendering.set(None);
                                            });
                                        }
                                    },
                                    if rendering() == Some(take.id.clone()) {
                                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                                    } else {
                                        Icon { name: IconName::Disc3, class: "size-4" }
                                    }
                                }
                                button {
                                    r#type: "button",
                                    class: "flex size-8 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:text-negative disabled:opacity-60",
                                    disabled: deleting() == Some(take.id.clone()),
                                    "aria-label": t.with("takesPanel.deleteLabel", &[("date", format_date(take.created_at, &t).into())]),
                                    title: t.t("takesPanel.delete"),
                                    onclick: {
                                        let take_id = take.id.clone();
                                        move |_| pending_delete.set(Some(take_id.clone()))
                                    },
                                    if deleting() == Some(take.id.clone()) {
                                        Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                                    } else {
                                        Icon { name: IconName::Trash2, class: "size-4" }
                                    }
                                }
                            }
                            TakeMixes { track_id: track.id.clone(), take_id: take.id.clone(), rendered }
                        }
                    }
                }
            }
            div { class: "mt-3",
                ErrorMessage { error: load_error }
                ErrorMessage { error: action_error() }
            }
            ConfirmDialog {
                open: pending_delete().is_some(),
                title: t.t("takesPanel.deleteTitle"),
                message: t.t("takesPanel.deleteMessage"),
                confirm_label: t.t("takesPanel.delete"),
                busy: deleting().is_some(),
                onconfirm: confirm,
                oncancel: move |_| pending_delete.set(None),
            }
        }
    }
}

/// A Take's Mixes, compact under its row; nothing while it has none.
#[component]
fn TakeMixes(track_id: TrackId, take_id: TakeId, rendered: Signal<u64>) -> Element {
    let backend = use_context::<AppBackend>();
    let mut mixes = use_resource({
        let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
        move || {
            rendered();
            let (backend, track_id, take_id) = (backend.clone(), track_id.clone(), take_id.clone());
            async move { backend.mixes(track_id, take_id).await }
        }
    });
    use_future(move || async move {
        loop {
            crate::timer::sleep(MIX_POLL).await;
            if matches!(&*mixes.peek(), Some(Ok(list)) if list.iter().any(|mix| mix.in_progress())) {
                mixes.restart();
            }
        }
    });
    let list = match &*mixes.read() {
        Some(Ok(list)) if !list.is_empty() => list.clone(),
        _ => return rsx! {},
    };
    rsx! {
        div { class: "mt-2 pl-12",
            MixList { track_id, take_id, mixes: list, compact: true, onchanged: move |_| mixes.restart() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_lights_the_stretch_of_the_song_the_take_covers() {
        let bars = take_span_bars(0, 50_000, Some(100_000), "k");
        assert_eq!(bars.len(), BARS);
        assert!(bars[..20].iter().all(|(_, lit)| *lit));
        assert!(bars[20..].iter().all(|(_, lit)| !*lit));
    }

    #[test]
    fn without_the_songs_length_the_strip_is_lit_end_to_end() {
        assert!(take_span_bars(10_000, 5_000, None, "k").iter().all(|(_, lit)| *lit));
    }

    #[test]
    fn the_bar_heights_are_fixed_by_the_take() {
        assert_eq!(take_span_bars(0, 1, Some(2), "abc"), take_span_bars(0, 1, Some(2), "abc"));
        assert_ne!(take_span_bars(0, 1, Some(2), "abc"), take_span_bars(0, 1, Some(2), "abd"));
        assert!(take_span_bars(0, 1, Some(2), "abc").iter().all(|(height, _)| (22.0..=92.0).contains(height)));
    }
}
