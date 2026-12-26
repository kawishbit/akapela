//! Akapela's native app: the Library on this device and the Sing screen, over
//! the shared core (`akapela-core`) and the native engine (`akapela-audio`).

mod library;
mod sing;

use std::path::PathBuf;

use akapela_audio::Engine;
use akapela_core::{Library, LocalBackend, TrackId};
use dioxus::prelude::*;

/// The backend this build talks to. A Remote one comes with the server.
pub type AppBackend = LocalBackend;

#[derive(Clone, PartialEq)]
pub enum Screen {
    Library,
    Sing(TrackId),
}

fn main() {
    dioxus::launch(App);
}

/// Where the Library lives: `AKAPELA_DATA_DIR` if set, else the platform's
/// app data directory (the app's files directory on Android).
fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AKAPELA_DATA_DIR") {
        return dir.into();
    }
    #[cfg(target_os = "android")]
    if let Ok(dir) = akapela_audio::android::files_dir() {
        return dir.join("library");
    }
    #[cfg(not(target_os = "android"))]
    if let Some(dir) = dirs::data_dir() {
        return dir.join("Akapela");
    }
    std::env::temp_dir().join("Akapela")
}

#[component]
fn App() -> Element {
    let library = use_hook(|| Library::open(data_dir()).map(LocalBackend::new).map_err(|e| e.to_string()));
    let content = match library {
        Ok(backend) => rsx! { Ready { backend } },
        Err(error) => rsx! {
            main { class: "page",
                h1 { class: "title", "Akapela" }
                p { class: "error", "Could not open the Library in {data_dir().display()}: {error}" }
            }
        },
    };
    rsx! {
        style { {CSS} }
        {content}
    }
}

/// Android asks for the microphone at runtime, and the engine opens the
/// microphone when it starts, so it starts only once that is allowed.
#[component]
fn Ready(backend: AppBackend) -> Element {
    #[cfg(target_os = "android")]
    {
        let mut allowed = use_signal(|| akapela_audio::android::microphone_allowed().unwrap_or(false));
        use_future(move || async move {
            while !allowed() {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                allowed.set(akapela_audio::android::microphone_allowed().unwrap_or(false));
            }
        });
        if !allowed() {
            return rsx! {
                main { class: "page",
                    h1 { class: "title", "Akapela" }
                    p { class: "muted", "Akapela records your voice while you sing, so it needs the microphone." }
                    button { class: "primary",
                        onclick: move |_| { let _ = akapela_audio::android::request_microphone(); },
                        "Allow microphone"
                    }
                }
            };
        }
    }
    rsx! { Shell { backend } }
}

#[component]
fn Shell(backend: AppBackend) -> Element {
    use_context_provider(|| backend.clone());
    use_context_provider(Engine::start);
    let screen = use_context_provider(|| Signal::new(Screen::Library));
    match screen() {
        Screen::Library => rsx! { library::LibraryScreen {} },
        Screen::Sing(id) => rsx! { sing::SingScreen { key: "{id}", id } },
    }
}

/// `m:ss` for a duration or position in milliseconds.
pub fn clock(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

const CSS: &str = include_str!("style.css");
