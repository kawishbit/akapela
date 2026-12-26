//! The Library screen: every Track on this device, and Import.

use akapela_core::{Backend, Track, TrackId};
use dioxus::prelude::*;

use crate::device::use_t;
use crate::ui::ErrorMessage;
use crate::{AppBackend, ImportStatus, LibraryVersion, Screen, clock};

#[component]
pub fn LibraryScreen(query: String) -> Element {
    let backend = use_context::<AppBackend>();
    let mut screen = use_context::<Signal<Screen>>();
    let mut version = use_context::<LibraryVersion>().0;
    let status = use_context::<ImportStatus>().0;
    let mut message = use_signal(String::new);
    let t = use_t();

    let tracks = use_resource({
        let backend = backend.clone();
        use_reactive!(|query| {
            version();
            let backend = backend.clone();
            async move { backend.tracks(query).await }
        })
    });

    let delete = move |id: TrackId| {
        let backend = backend.clone();
        spawn(async move {
            if let Err(error) = backend.delete_track(id).await {
                message.set(t.describe_error(&error, None).message);
            }
            version += 1;
        });
    };

    rsx! {
        main { class: "mx-auto max-w-7xl px-6 pb-44 pt-6 sm:pb-32",
            h1 { class: "mb-6 text-4xl font-black leading-none tracking-tight sm:text-5xl", {t.t("nav.library")} }
            if let Some(status) = status() { p { class: "muted", "{status}" } }
            if !message().is_empty() { p { class: "error", "{message}" } }
            match &*tracks.read() {
                None => rsx! { p { class: "muted", {t.t("jobs.loading")} } },
                Some(Err(error)) => rsx! { ErrorMessage { error: Some(t.describe_error(error, None)) } },
                Some(Ok(list)) if list.is_empty() => rsx! { Empty {} },
                Some(Ok(list)) => rsx! {
                    ul { class: "tracks",
                        for track in list.iter().cloned() {
                            TrackRow {
                                key: "{track.id}",
                                track: track.clone(),
                                onopen: move |id| screen.set(Screen::Sing(id)),
                                ondelete: delete.clone(),
                            }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn Empty() -> Element {
    rsx! {
        section { class: "panel empty",
            h2 { "Nothing to sing yet" }
            if cfg!(target_os = "android") {
                p { class: "muted", "Importing on Android comes next. For now, import on the desktop app." }
            } else {
                p { class: "muted", "Import an audio file (WAV, FLAC, MP3, M4A or Ogg) to make your first Track." }
            }
        }
    }
}

#[component]
fn TrackRow(track: Track, onopen: EventHandler<TrackId>, ondelete: EventHandler<TrackId>) -> Element {
    let mut confirming = use_signal(|| false);
    let id = track.id.clone();
    rsx! {
        li { class: "track",
            button { class: "track-open", onclick: { let id = id.clone(); move |_| onopen.call(id.clone()) },
                span { class: "track-title", "{track.title}" }
                span { class: "muted", "{clock(track.duration_ms.unwrap_or(0))}" }
            }
            if confirming() {
                button { class: "secondary danger", onclick: { let id = id.clone(); move |_| ondelete.call(id.clone()) }, "Delete Track and Takes" }
                button { class: "secondary", onclick: move |_| confirming.set(false), "Keep" }
            } else {
                button { class: "secondary", onclick: move |_| confirming.set(true), "Delete" }
            }
        }
    }
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub async fn pick_audio_file() -> Option<std::path::PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Import a Track")
        .add_filter("Audio", &["wav", "flac", "mp3", "m4a", "aac", "ogg"])
        .pick_file()
        .await
        .map(|file| file.path().to_path_buf())
}

#[cfg(target_os = "android")]
pub async fn pick_audio_file() -> Option<std::path::PathBuf> {
    None
}
