//! A Track's page: the poster, sticky beside the Mixing desk, with
//! everything about the song on it and the way to play or Sing it.

use std::time::Duration;

use akapela_core::format::format_duration;
use akapela_core::i18n::{ErrorText, Param};
use akapela_core::{Backend, BackingSource, ErrorCode, ImportState, JobState, SourceKind, TrackId, TrackWithJob};
use dioxus::prelude::*;

use crate::device::use_t;
use crate::icons::IconName;
use crate::library::LinkRetry;
use crate::player::use_player;
use crate::track_edit::TrackEditDialog;
use crate::ui::{ErrorMessage, Icon};
use crate::{AppBackend, LibraryVersion, Screen};

/// How often the page asks again while the Track is still importing.
const POLL: Duration = Duration::from_secs(1);

#[component]
pub fn TrackPage(id: TrackId) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let version = use_context::<LibraryVersion>().0;
    let mut screen = use_context::<Signal<Screen>>();
    let mut asked = use_signal(|| 0u32);

    let track = use_resource({
        let (backend, id) = (backend.clone(), id.clone());
        move || {
            asked();
            version();
            let (backend, id) = (backend.clone(), id.clone());
            async move { backend.track_with_job(id).await }
        }
    });
    let loaded = move || track.read().as_ref().and_then(|answer| answer.as_ref().ok()).cloned();

    // Keep the page current while the import runs.
    use_future(move || async move {
        loop {
            crate::timer::sleep(POLL).await;
            let importing = track.peek().as_ref().and_then(|a| a.as_ref().ok()).map(|t| t.track.import_state)
                == Some(ImportState::Importing);
            if importing {
                asked += 1;
            }
        }
    });

    // Opening a ready Track makes it the player's current one, so play is a tap away.
    let player = use_player();
    use_effect({
        let backend = backend.clone();
        move || {
            if let Some(found) = loaded()
                && found.track.import_state == ImportState::Ready
            {
                player.open(&backend, &found.track, t);
            }
        }
    });

    match &*track.read() {
        None => rsx! { main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32" } },
        Some(Err(error)) if error.code() == ErrorCode::trackNotFound => rsx! {
            main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
                section { class: "flex flex-col items-center rounded-[24px] bg-surface px-6 py-16 text-center",
                    h1 { class: "text-2xl font-extrabold tracking-tight", {t.t("track.notFound")} }
                    p { class: "mt-2 text-sm text-text-muted", {t.t("track.notFoundBody")} }
                    button {
                        r#type: "button",
                        class: "mt-6 inline-flex h-11 items-center rounded-pill bg-card px-5 text-sm font-bold text-text transition hover:bg-card-alt",
                        onclick: move |_| screen.set(Screen::Library(String::new())),
                        {t.t("common.library")}
                    }
                }
            }
        },
        Some(Err(error)) => rsx! {
            main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
                div { class: "rounded-[12px] bg-surface p-3", ErrorMessage { error: Some(t.describe_error(error, None)) } }
            }
        },
        Some(Ok(found)) => rsx! {
            main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
                crate::queue::UpNextPrompt { track_id: found.track.id.clone(), recorded: false }
                TrackLoaded { track: found.clone(), onchanged: move |_| asked += 1 }
            }
        },
    }
}

#[component]
fn TrackLoaded(track: TrackWithJob, onchanged: EventHandler<()>) -> Element {
    let t = use_t();
    let mut editing = use_signal(|| false);
    let ready = track.track.import_state == ImportState::Ready;
    rsx! {
        div { class: "grid grid-cols-1 gap-7 lg:grid-cols-[minmax(0,360px)_minmax(0,1fr)] xl:grid-cols-[400px_minmax(0,1fr)]",
            // Keyed on the Track's last change, so a new cover is sampled afresh.
            Poster { key: "{track.track.updated_at}", track: track.clone(), onedit: move |_| editing.set(true), onchanged }
            if ready {
                // The Mixing desk: the Adjustments, then the words, the Takes
                // and the Stems, each filled in by its own slice.
                Desk { track: track.clone(), onchanged }
            } else {
                section { class: "flex flex-col justify-center rounded-[24px] bg-surface p-8 text-text-muted lg:min-h-96",
                    p { class: "text-lg font-bold text-text",
                        if track.track.import_state == ImportState::Importing { {t.t("track.importingTitle")} } else { {t.t("track.failedTitle")} }
                    }
                    p { class: "mt-2 max-w-md text-sm",
                        if track.track.import_state == ImportState::Importing { {t.t("track.importingBody")} } else { {t.t("track.failedBody")} }
                    }
                }
            }
        }
        if editing() {
            TrackEditDialog {
                key: "{track.track.id}",
                track: track.clone(),
                onsaved: move |_| { editing.set(false); onchanged.call(()) },
                onchanged: move |_| onchanged.call(()),
                oncancel: move |_| editing.set(false),
            }
        }
    }
}

/// The poster: the cover is the left half of the screen, and everything
/// about the song sits on it, painted the cover's own colour below. It stays
/// in view, the height of the window, while the desk beside it scrolls.
#[component]
fn Poster(track: TrackWithJob, onedit: EventHandler<()>, onchanged: EventHandler<()>) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let player = use_player();
    let mut screen = use_context::<Signal<Screen>>();
    let mut retrying = use_signal(|| false);
    let mut action_error = use_signal(|| None::<ErrorText>);
    let mut cover_missing = use_signal(|| false);

    let id = track.track.id.clone();
    let field = use_resource({
        let (backend, id) = (backend.clone(), id.clone());
        move || {
            let (backend, id) = (backend.clone(), id.clone());
            async move { backend.poster_field(id).await.ok().flatten() }
        }
    });
    let field = field.read().clone().flatten().filter(|_| !cover_missing());
    let poster_style = field
        .as_ref()
        .map(|f| format!("--field: {}; --on: {}", f.color, if f.pale { "#170f26" } else { "#fff" }))
        .unwrap_or_default();

    let state = player.state.read();
    let current = state.holds(&id);
    let playing = current && state.playing;
    let loading = current && state.loading;
    let play_disabled = current && (state.loading || state.error.is_some());
    let player_error = if current { state.error.clone() } else { None };
    drop(state);

    let item = &track.track;
    let ready = item.import_state == ImportState::Ready;
    let source = match item.source_kind {
        SourceKind::Youtube => t.t("track.fromYoutube"),
        _ => t.with("track.uploadedFrom", &[("file", Param::from(item.source_ref.as_str()))]),
    };
    let backing = match (item.backing_source, item.stems_model) {
        (BackingSource::Stems, Some(model)) => t.with(
            "track.onStems",
            &[("model", Param::from(t.t(&format!("separationModels.labels.{}", model.as_str())).as_str()))],
        ),
        _ => t.t("backingSources.original"),
    };
    let artist = item.artist.clone().unwrap_or_else(|| t.t("common.unknownArtist"));
    let duration = format_duration(item.duration_ms);
    let failure = track.job.as_ref().map(|job| t.describe_job_failure(job));
    let progress = track.job.as_ref().filter(|job| job.state == JobState::Running).map(|job| job.progress);
    let cover_url = backend.cover_url(item);
    let sing_id = id.clone();
    let add_to_queue = crate::queue::use_add_to_queue();

    rsx! {
        div { class: "flex flex-col gap-4 lg:sticky lg:top-[var(--page-sticky-top)] lg:self-start",
            section {
                class: "poster relative flex flex-col overflow-hidden rounded-[22px] lg:h-[max(34rem,calc(100dvh-var(--page-chrome)))]",
                style: "{poster_style}",
                div { class: "relative shrink-0",
                    if let Some(edge) = field.as_ref().and_then(|f| f.edge.clone()) {
                        img { src: "{edge}", alt: "", class: "poster-edge" }
                    }
                    if cover_missing() {
                        div { class: "aspect-square w-full" }
                    } else {
                        img {
                            src: "{cover_url}",
                            alt: t.with("trackCard.cover", &[("title", Param::from(item.title.as_str()))]),
                            class: if ready { "poster-cover relative block aspect-square w-full object-cover" } else { "poster-cover relative block aspect-square w-full object-cover opacity-40" },
                            width: "512",
                            height: "512",
                            onerror: move |_| cover_missing.set(true),
                        }
                    }
                }
                div { class: "flex-1" }

                if item.import_state == ImportState::Importing {
                    div { class: "absolute inset-x-0 top-1/3 flex flex-col items-center gap-2 text-center text-white",
                        Icon { name: IconName::LoaderCircle, class: "size-9 animate-spin text-accent" }
                        p { class: "text-sm font-bold",
                            match progress {
                                Some(progress) => t.with("trackCard.importing", &[("progress", Param::from(progress))]),
                                None => t.t("trackCard.waiting"),
                            }
                        }
                    }
                } else if item.import_state == ImportState::Failed {
                    div { class: "absolute inset-x-0 top-1/3 flex justify-center",
                        Icon { name: IconName::CircleX, class: "size-14 text-negative" }
                    }
                }

                button {
                    r#type: "button",
                    class: "absolute right-3 top-3 flex size-10 items-center justify-center rounded-full bg-black/50 text-white backdrop-blur transition hover:bg-black/75",
                    "aria-label": t.t("track.editLabel"),
                    title: t.t("common.edit"),
                    onclick: move |_| onedit.call(()),
                    Icon { name: IconName::Pencil, class: "size-4" }
                }

                div { class: "relative -mt-14 p-6 pt-0 lg:-mt-28",
                    if ready {
                        span { class: "poster-glass mb-3 inline-flex h-[26px] items-center gap-1.5 rounded-pill px-2.5 text-xs font-bold backdrop-blur",
                            Icon { name: IconName::Layers, class: "size-3.5" }
                            "{backing}"
                        }
                    }
                    h1 { class: "break-words text-4xl font-black leading-none tracking-[-0.04em] sm:text-[46px]", "{item.title}" }
                    p { class: "mt-2 truncate opacity-80",
                        span { "{artist}" }
                        if ready { span { " · {duration}" } }
                        span { " · {source}" }
                    }
                    if ready {
                        div { class: "mt-[18px] flex flex-wrap items-center gap-2.5",
                            button {
                                r#type: "button",
                                class: "inline-flex h-[52px] items-center gap-2 rounded-pill bg-accent px-[26px] text-[15px] font-bold text-accent-ink shadow-glow transition hover:brightness-110",
                                onclick: move |_| screen.set(Screen::Sing(sing_id.clone())),
                                Icon { name: IconName::MicVocal, class: "size-4" }
                                {t.t("common.sing")}
                            }
                            button {
                                r#type: "button",
                                class: "poster-glass inline-flex h-[52px] items-center gap-2 rounded-pill px-[26px] text-[15px] font-bold backdrop-blur transition disabled:opacity-60",
                                disabled: play_disabled,
                                onclick: move |_| player.toggle(t),
                                if loading {
                                    Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                                } else if playing {
                                    Icon { name: IconName::Pause, class: "size-4 fill-current" }
                                } else {
                                    Icon { name: IconName::Play, class: "size-4 fill-current" }
                                }
                                if playing { {t.t("common.pause")} } else { {t.t("common.play")} }
                            }
                            button {
                                r#type: "button",
                                class: "poster-glass flex size-[52px] items-center justify-center rounded-full backdrop-blur transition",
                                "aria-label": t.t("common.addToQueue"),
                                title: t.t("common.addToQueue"),
                                onclick: { let (id, title) = (id.clone(), item.title.clone()); move |_| add_to_queue.ask(id.clone(), title.clone()) },
                                Icon { name: IconName::ListPlus, class: "size-5" }
                            }
                        }
                    }
                }
            }

            if item.import_state == ImportState::Failed {
                div { class: "flex flex-col gap-3 rounded-[20px] bg-surface p-5",
                    ErrorMessage { error: failure }
                    if track.needs_youtube_link() {
                        LinkRetry { id: id.clone(), title: item.title.clone(), onretried: move |_| onchanged.call(()) }
                    } else {
                        button {
                            r#type: "button",
                            class: "inline-flex h-11 items-center gap-2 self-start rounded-pill bg-card px-5 text-sm font-bold text-text transition hover:bg-card-alt disabled:opacity-60",
                            disabled: retrying(),
                            onclick: {
                                let (backend, id) = (backend.clone(), id.clone());
                                move |_| {
                                    let (backend, id) = (backend.clone(), id.clone());
                                    retrying.set(true);
                                    action_error.set(None);
                                    spawn(async move {
                                        match backend.retry_import(id, None).await {
                                            Ok(_) => onchanged.call(()),
                                            Err(error) => action_error.set(Some(t.describe_error(&error, None))),
                                        }
                                        retrying.set(false);
                                    });
                                }
                            },
                            if retrying() {
                                Icon { name: IconName::LoaderCircle, class: "size-4 animate-spin" }
                            }
                            {t.t("track.retryImport")}
                        }
                    }
                }
            }
            ErrorMessage { error: player_error }
            ErrorMessage { error: action_error() }
        }
    }
}

/// Everything that changes the sound, then the words, the Takes, and where they came from.
#[component]
fn Desk(track: TrackWithJob, onchanged: EventHandler<()>) -> Element {
    let backend = use_context::<AppBackend>();
    let t = use_t();
    let player = use_player();
    let state = player.state.read();
    let current = state.holds(&track.track.id);
    let adjustments = if current { state.adjustments } else { track.track.adjustments };
    let save_error = if current { state.save_error.clone() } else { None };
    drop(state);
    rsx! {
        div { class: "flex min-w-0 flex-col gap-4",
            crate::adjustments::AdjustmentsPanel {
                adjustments,
                onchange: move |next| player.set_adjustments(&backend, next, t),
            }
            ErrorMessage { error: save_error }
            crate::lyrics_panel::WordsPanels { key: "{track.track.id}", track: track.track.clone(), onchanged }
            crate::takes_panel::TakesPanel { track: track.track.clone() }
        }
    }
}
