//! The Library screen: every Track on this device, and Import.

use akapela_core::{Backend, Track, TrackId};
use dioxus::prelude::*;

use crate::{AppBackend, Screen, clock};

#[component]
pub fn LibraryScreen() -> Element {
    let backend = use_context::<AppBackend>();
    let mut screen = use_context::<Signal<Screen>>();
    let mut refresh = use_signal(|| 0u32);
    let mut importing = use_signal(|| false);
    let mut message = use_signal(String::new);

    let tracks = use_resource({
        let backend = backend.clone();
        move || {
            refresh();
            let backend = backend.clone();
            async move { backend.tracks(String::new()).await }
        }
    });

    let import = {
        let backend = backend.clone();
        move |_| {
            let backend = backend.clone();
            spawn(async move {
                let Some(path) = pick_audio_file().await else { return };
                importing.set(true);
                message.set(String::new());
                match backend.import_file(path).await {
                    Ok(track) => message.set(format!("Imported {}", track.title)),
                    Err(e) => message.set(format!("Could not import: {e}")),
                }
                importing.set(false);
                refresh += 1;
            });
        }
    };

    let delete = move |id: TrackId| {
        let backend = backend.clone();
        spawn(async move {
            if let Err(e) = backend.delete_track(id).await {
                message.set(format!("Could not delete: {e}"));
            }
            refresh += 1;
        });
    };

    rsx! {
        main { class: "page",
            header { class: "bar",
                h1 { class: "title", "Library" }
                if cfg!(not(target_os = "android")) {
                    button { class: "primary", disabled: importing(), onclick: import,
                        if importing() { "Importing…" } else { "Import" }
                    }
                }
            }
            if !message().is_empty() { p { class: "muted", "{message}" } }
            match &*tracks.read() {
                None => rsx! { p { class: "muted", "Loading…" } },
                Some(Err(e)) => rsx! { p { class: "error", "Could not read the Library: {e}" } },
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

#[cfg(not(target_os = "android"))]
async fn pick_audio_file() -> Option<std::path::PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Import a Track")
        .add_filter("Audio", &["wav", "flac", "mp3", "m4a", "aac", "ogg"])
        .pick_file()
        .await
        .map(|file| file.path().to_path_buf())
}

#[cfg(target_os = "android")]
async fn pick_audio_file() -> Option<std::path::PathBuf> {
    None
}
