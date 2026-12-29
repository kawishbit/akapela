//! Akapela's App: the one Dioxus UI over the shared core (`akapela-core`) and
//! the native engine (`akapela-audio`).

mod adjustments;
mod backend;
#[cfg(not(target_arch = "wasm32"))]
mod bring_over;
mod dates;
mod device;
#[cfg(test)]
mod i18n_keys;
mod icons;
mod importer;
mod jobs;
mod library;
mod lyrics_panel;
mod lyrics_view;
mod mix_list;
mod player;
mod player_bar;
mod playlist_import;
mod queue;
mod recorder;
mod review;
mod settings;
mod shell;
mod sing;
mod takes_panel;
mod timer;
mod tonight;
mod track;
mod track_edit;
mod ui;

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use akapela_audio::Engine;
use akapela_core::prefs::Appearance;
use dioxus::prelude::*;

pub use backend::AppBackend;
use device::{use_device_provider, use_t};
use settings::SettingsPage;
pub use shell::Screen;
use shell::{AppHeader, ErrorPage, MobileTabs, PlaceholderPage, use_navigation_provider};

/// Bumped whenever the Library changes, so the screens listing it read it again.
#[derive(Clone, Copy)]
pub struct LibraryVersion(pub Signal<u32>);

fn main() {
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    {
        // Before anything starts a thread: `.env` sets variables the rest reads.
        akapela_core::env_file::load_from_current_dir();
        use dioxus::desktop::{Config, LogicalPosition, LogicalSize, WindowBuilder};
        let saved = device::prefs_file().load().window;
        let (width, height) = akapela_core::prefs::DEFAULT_WINDOW_SIZE;
        let mut window = WindowBuilder::new()
            .with_title("Akapela")
            .with_min_inner_size(LogicalSize::new(
                akapela_core::prefs::MIN_WINDOW_SIZE.0,
                akapela_core::prefs::MIN_WINDOW_SIZE.1,
            ))
            .with_inner_size(LogicalSize::new(width, height));
        if let Some(bounds) = saved {
            window = window
                .with_inner_size(LogicalSize::new(bounds.width, bounds.height))
                .with_position(LogicalPosition::new(bounds.x, bounds.y));
        }
        let config = Config::new().with_window(window).with_menu(None).with_background_color((14, 10, 22, 255));
        dioxus::LaunchBuilder::desktop().with_cfg(config).launch(App);
    }
    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
    dioxus::launch(App);
}

/// Where the Library lives: `AKAPELA_DATA_DIR` if set, else the platform's
/// app data directory (the app's files directory on Android).
#[cfg(not(target_arch = "wasm32"))]
fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AKAPELA_DATA_DIR") {
        return dir.into();
    }
    #[cfg(target_os = "android")]
    if let Ok(dir) = akapela_audio::android::files_dir() {
        return dir.join("library");
    }
    // Beside, never inside, the Desktop App's own folder, which shares the name on some systems.
    #[cfg(not(target_os = "android"))]
    if let Some(dir) = dirs::data_dir() {
        return dir.join("Akapela").join("library");
    }
    std::env::temp_dir().join("Akapela")
}

#[component]
fn App() -> Element {
    let prefs = use_device_provider();
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    window::use_remembered_bounds(prefs);
    let theme = match prefs.read().appearance {
        Appearance::System => None,
        chosen => Some(chosen.as_str()),
    };
    let language = use_t().language.as_str();
    rsx! {
        style { {CSS} }
        div { class: "akapela-root", "data-theme": theme, lang: language, Start {} }
    }
}

/// A Standalone App's first launch offers to bring a Nuxt-era library over.
#[cfg(not(target_arch = "wasm32"))]
#[component]
fn Start() -> Element {
    let mut offer = use_signal(|| bring_over::offer(&data_dir()));
    match offer() {
        Some(from) => rsx! { bring_over::BringOverPage { from, to: data_dir(), ondone: move |_| offer.set(None) } },
        None => rsx! { Opened {} },
    }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn Start() -> Element {
    rsx! { Opened {} }
}

/// The Library, or the Server, once there is no library left to bring over.
#[component]
fn Opened() -> Element {
    #[cfg(not(target_arch = "wasm32"))]
    let backend = use_hook(|| AppBackend::choose(data_dir()));
    #[cfg(target_arch = "wasm32")]
    let backend = use_hook(AppBackend::choose);
    match backend {
        Ok(backend) => rsx! { Ready { backend } },
        Err(error) => rsx! { ErrorPage { message: error, details: None, onback: move |_| {} } },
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
    #[cfg(not(target_arch = "wasm32"))]
    use_context_provider(Engine::start);
    #[cfg(not(target_arch = "wasm32"))]
    covers::use_cover_handler(&backend);
    #[cfg(not(target_arch = "wasm32"))]
    covers::use_mix_handler(&backend);
    player::use_player_provider();
    // Tonight is the home screen, and what is on the TV at a party.
    let screen = use_context_provider(|| Signal::new(Screen::Tonight));
    use_navigation_provider(screen);
    use_context_provider(|| LibraryVersion(Signal::new(0)));
    library::use_library_place_provider();
    let importer = importer::use_importer_provider(screen);
    jobs::use_jobs_provider(backend.clone());
    queue::use_queue_provider(backend.clone(), screen);

    let current = screen();
    // Immersive: no header, tabs or floating player.
    if let Screen::Sing(id) = &current {
        return rsx! { sing::SingScreen { key: "{id}", id: id.clone() } };
    }
    let reviewing = matches!(current, Screen::Review(..));
    rsx! {
        importer::DropZone {
            AppHeader { onimport: move |_| importer.open() }
            match current {
                Screen::Tonight => rsx! { tonight::TonightPage {} },
                Screen::Library(query) => rsx! { library::LibraryScreen { query } },
                Screen::Memos => rsx! { PlaceholderPage { title_key: "nav.memos" } },
                Screen::Jobs => rsx! { jobs::JobsPage {} },
                Screen::Settings => rsx! { SettingsPage {} },
                Screen::Track(id) => rsx! { track::TrackPage { key: "{id}", id } },
                Screen::Review(id, take_id) => rsx! { review::ReviewScreen { key: "{take_id}", id, take_id } },
                Screen::PlaylistImport(url) => rsx! { playlist_import::PlaylistImportPage { key: "{url}", url } },
                Screen::Sing(_) => rsx! {},
            }
            // The Review screen plays the Take itself; the player bar would only conflict with it.
            if !reviewing {
                player_bar::PlayerBar {}
            }
            MobileTabs {}
            importer::ImportDialog {}
            queue::AddToQueueDialog {}
            queue::SingChoiceDialog {}
        }
    }
}

/// `m:ss`, or `h:mm:ss` from an hour up, for a duration or position in milliseconds.
pub fn clock(ms: i64) -> String {
    akapela_core::format::format_duration(Some(ms.max(0)))
}

const CSS: &str = include_str!("../assets/app.gen.css");

/// Covers and rendered Mixes of the Library on this device, served to the
/// page at `/covers/<id>` and `/mixes/<track>/takes/<take>/mixes/<mix>/audio`.
#[cfg(not(target_arch = "wasm32"))]
mod covers {
    use akapela_core::TrackId;
    use akapela_core::cover::cover_content_type;
    use dioxus::desktop::use_asset_handler;
    use dioxus::desktop::wry::http::{Response, StatusCode};

    use crate::AppBackend;

    /// A Mix's MP3, or its WAV under `?format=wav`, for the page's audio player.
    pub fn use_mix_handler(backend: &AppBackend) {
        let AppBackend::Local(local) = backend.clone() else { return };
        use_asset_handler("mixes", move |request, responder| {
            let path: Vec<String> = request.uri().path().split('/').map(str::to_owned).collect();
            let wav = request.uri().query() == Some("format=wav");
            let local = local.clone();
            std::thread::spawn(move || {
                // ["", "mixes", track, "takes", take, "mixes", mix, "audio"]
                let found = match path.as_slice() {
                    [_, _, track, _, take, _, mix, _] => local
                        .library()
                        .mix_file(&TrackId(track.clone()), &akapela_core::TakeId(take.clone()), mix, wav)
                        .ok()
                        .and_then(|file| std::fs::read(file).ok()),
                    _ => None,
                };
                let response = match found {
                    Some(bytes) => Response::builder()
                        .header("Content-Type", if wav { "audio/wav" } else { "audio/mpeg" })
                        .body(bytes),
                    None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
                };
                responder.respond(response.expect("a Mix response is always well formed"));
            });
        });
    }

    pub fn use_cover_handler(backend: &AppBackend) {
        let AppBackend::Local(local) = backend.clone() else { return };
        use_asset_handler("covers", move |request, responder| {
            let id = request.uri().path().trim_start_matches("/covers/").to_owned();
            let local = local.clone();
            std::thread::spawn(move || {
                let found = local.library().cover_file(&TrackId(id)).ok().and_then(|path| {
                    let bytes = std::fs::read(&path).ok()?;
                    Some((bytes, cover_content_type(&path.to_string_lossy())))
                });
                let response = match found {
                    Some((bytes, kind)) => {
                        Response::builder().header("Content-Type", kind).header("Cache-Control", "no-cache").body(bytes)
                    }
                    None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
                };
                responder.respond(response.expect("a cover response is always well formed"));
            });
        });
    }
}

/// Where the window was, remembered per device.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
mod window {
    use akapela_core::prefs::{Bounds, DevicePrefs, restore_bounds};
    use dioxus::desktop::tao::event::{Event, WindowEvent};
    use dioxus::desktop::{LogicalPosition, LogicalSize, use_wry_event_handler, window};
    use dioxus::prelude::*;

    fn logical_bounds() -> Option<Bounds> {
        let window = window();
        let scale = window.scale_factor();
        let position = window.outer_position().ok()?.to_logical::<f64>(scale);
        let size = window.inner_size().to_logical::<f64>(scale);
        Some(Bounds { x: position.x, y: position.y, width: size.width, height: size.height })
    }

    /// Brings a window saved on a display that is gone back into view, and
    /// remembers where it is whenever it moves or is resized.
    pub fn use_remembered_bounds(mut prefs: Signal<DevicePrefs>) {
        use_hook(move || {
            let window = window();
            let displays: Vec<Bounds> = window
                .available_monitors()
                .map(|monitor| {
                    let scale = monitor.scale_factor();
                    let position = monitor.position().to_logical::<f64>(scale);
                    let size = monitor.size().to_logical::<f64>(scale);
                    Bounds { x: position.x, y: position.y, width: size.width, height: size.height }
                })
                .collect();
            let saved = prefs.peek().window;
            if saved.is_some() && !displays.is_empty() {
                let bounds = restore_bounds(saved, &displays);
                if Some(bounds) != saved {
                    window.set_outer_position(LogicalPosition::new(bounds.x, bounds.y));
                    window.set_inner_size(LogicalSize::new(bounds.width, bounds.height));
                }
            }
        });
        use_wry_event_handler(move |event, _| {
            if let Event::WindowEvent { event: WindowEvent::Moved(_) | WindowEvent::Resized(_), .. } = event
                && let Some(bounds) = logical_bounds()
                && prefs.peek().window != Some(bounds)
            {
                prefs.write().window = Some(bounds);
            }
        });
    }
}
