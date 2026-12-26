//! The floating player: a pill that appears once a Track is loaded, so a
//! Backing Track started on the Track page can be paused from the Library.
//! Nothing is drawn while nothing is loaded. Sits above the phone's tab bar.

use akapela_core::format::{format_duration, format_gain, format_pitch, format_tempo};
use akapela_core::i18n::Param;
use akapela_core::prefs::{VOLUME_MAX, VOLUME_MIN};
use dioxus::prelude::*;

use crate::Screen;
use crate::device::{use_prefs, use_t};
use crate::icons::IconName;
use crate::player::use_player;
use crate::ui::{Icon, range_fill_percent};

#[component]
pub fn PlayerBar() -> Element {
    let t = use_t();
    let player = use_player();
    let prefs = use_prefs();
    let mut screen = use_context::<Signal<Screen>>();
    // The position shown while the thumb is dragged, before the seek is committed.
    let mut scrubbing = use_signal(|| None::<i64>);

    let state = player.state.read().clone();
    let Some(track) = state.track.clone() else { return rsx! {} };
    let shown = scrubbing().unwrap_or(state.position_ms);
    let remaining = (state.duration_ms - shown).max(0);
    let seekable = state.seekable();
    let max = state.duration_ms.max(1);
    let progress =
        if state.duration_ms > 0 { (shown as f64 / state.duration_ms as f64 * 100.0).min(100.0) } else { 0.0 };
    let adjustments = format!(
        "{} · {}",
        format_pitch(state.adjustments.effective_pitch_semitones(), t.language),
        format_tempo(state.adjustments.tempo_percent as i64)
    );
    let volume = prefs.read().volume;
    let artist = track.artist.clone().unwrap_or_else(|| t.t("common.unknownArtist"));
    let (open_id, sing_id) = (track.id.clone(), track.id.clone());

    rsx! {
        footer {
            class: "pointer-events-none fixed inset-x-0 bottom-[calc(4rem+env(safe-area-inset-bottom))] z-20 px-2 pb-2 sm:bottom-0 sm:px-4 sm:pb-4",
            "aria-label": t.t("playerBar.label"),
            div { class: "pointer-events-auto relative mx-auto flex max-w-3xl items-center gap-3 overflow-hidden rounded-[18px] border border-border bg-surface/95 p-2 shadow-[var(--shadow-heavy)] backdrop-blur sm:rounded-pill sm:pr-3",
                // Opens the Track's page, where its Adjustments are.
                button {
                    r#type: "button",
                    class: "flex min-w-0 flex-1 items-center gap-3 rounded-pill text-left outline-none focus-visible:ring-2 focus-visible:ring-text",
                    onclick: move |_| screen.set(Screen::Track(open_id.clone())),
                    img {
                        src: "{track.cover_url}",
                        alt: t.with("trackCard.cover", &[("title", Param::from(track.title.as_str()))]),
                        class: "size-11 shrink-0 rounded-[10px] bg-surface-mid object-cover sm:rounded-full",
                        width: "44",
                        height: "44",
                    }
                    div { class: "min-w-0",
                        p { class: "truncate text-sm font-bold text-text", "{track.title}" }
                        if let Some(error) = &state.error {
                            p { class: "truncate text-xs text-negative", title: error.details.clone(), "{error.message}" }
                        } else {
                            p { class: "truncate text-xs text-text-muted",
                                span { "{artist}" }
                                span { "aria-hidden": "true", " · " }
                                span { "aria-label": t.t("playerBar.adjustments"), "{adjustments}" }
                            }
                        }
                    }
                }

                div { class: "hidden w-56 shrink-0 items-center gap-2 md:flex lg:w-72",
                    span { class: "w-10 text-right text-xs tabular-nums text-text-muted", {format_duration(Some(shown))} }
                    input {
                        r#type: "range",
                        class: "range-neon h-9 min-w-0 flex-1 cursor-pointer disabled:cursor-default",
                        style: "--range-fill: {range_fill_percent(shown as f64, 0.0, max as f64)}",
                        min: "0",
                        max: "{max}",
                        step: "100",
                        value: "{shown}",
                        disabled: !seekable,
                        "aria-label": t.t("audioPlayer.seek"),
                        oninput: move |event| scrubbing.set(event.value().parse::<f64>().ok().map(|v| v as i64)),
                        onchange: move |event| {
                            scrubbing.set(None);
                            if let Ok(value) = event.value().parse::<f64>() {
                                player.seek(value as i64, t);
                            }
                        },
                    }
                    span { class: "w-10 text-xs tabular-nums text-text-muted", "-{format_duration(Some(remaining))}" }
                }

                div { class: "hidden shrink-0 items-center gap-1 lg:flex",
                    Icon {
                        name: if volume <= VOLUME_MIN { IconName::VolumeX } else { IconName::Volume2 },
                        class: "size-4 shrink-0 text-text-muted",
                    }
                    input {
                        r#type: "range",
                        class: "range-neon h-9 w-20 cursor-pointer",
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

                button {
                    r#type: "button",
                    class: "flex size-11 shrink-0 items-center justify-center rounded-full text-text-muted transition hover:bg-surface-mid hover:text-text",
                    "aria-label": t.t("common.sing"),
                    title: t.t("common.sing"),
                    onclick: move |_| {
                        player.close();
                        screen.set(Screen::Sing(sing_id.clone()));
                    },
                    Icon { name: IconName::MicVocal, class: "size-5" }
                }

                button {
                    r#type: "button",
                    class: "flex size-11 shrink-0 items-center justify-center rounded-full bg-accent text-accent-ink shadow-glow transition hover:brightness-110 disabled:bg-surface-mid disabled:text-text-muted disabled:shadow-none",
                    disabled: !seekable,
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

                // Where the song is, on a phone, where the seek bar does not fit.
                span {
                    class: "absolute inset-x-3 bottom-0 h-0.5 rounded-pill bg-neon md:hidden",
                    style: "width: calc((100% - 1.5rem) * {progress / 100.0})",
                    "aria-hidden": "true",
                }
            }
        }
    }
}
