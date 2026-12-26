//! This device's own preferences (`akapela_core::prefs`), in a context every
//! screen reads, and saved whenever they change. Also the Language they
//! choose, as a `Translator`.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::LazyLock;

use akapela_core::i18n::{Translator, resolve_language};
use akapela_core::prefs::DevicePrefs;
#[cfg(not(target_arch = "wasm32"))]
use akapela_core::prefs::PrefsFile;
use dioxus::prelude::*;

/// Where an App keeps its preferences: `AKAPELA_CONFIG_DIR` if set, else the
/// platform's config directory (the app's files directory on Android).
#[cfg(not(target_arch = "wasm32"))]
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AKAPELA_CONFIG_DIR") {
        return dir.into();
    }
    #[cfg(target_os = "android")]
    if let Ok(dir) = akapela_audio::android::files_dir() {
        return dir.join("config");
    }
    #[cfg(not(target_os = "android"))]
    if let Some(dir) = dirs::config_dir() {
        return dir.join("Akapela");
    }
    std::env::temp_dir().join("Akapela")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn prefs_file() -> PrefsFile {
    PrefsFile::in_dir(config_dir())
}

/// The system's languages, most preferred first.
static SYSTEM_LANGUAGES: LazyLock<Vec<String>> = LazyLock::new(|| sys_locale::get_locales().collect());

/// Loads the preferences into a context for the whole app, and saves them
/// whenever they change.
#[cfg(not(target_arch = "wasm32"))]
pub fn use_device_provider() -> Signal<DevicePrefs> {
    let prefs = use_context_provider(|| Signal::new(prefs_file().load()));
    let file = use_hook(|| std::rc::Rc::new(prefs_file()));
    use_effect(move || file.save(&prefs.read()));
    prefs
}

/// The Web App keeps them for the visit only, until browser storage comes.
#[cfg(target_arch = "wasm32")]
pub fn use_device_provider() -> Signal<DevicePrefs> {
    use_context_provider(|| Signal::new(DevicePrefs::default()))
}

pub fn use_prefs() -> Signal<DevicePrefs> {
    use_context::<Signal<DevicePrefs>>()
}

/// Words in the Language this device chose, or the system's. Reading it
/// subscribes the component, so a new pick re-renders it.
pub fn use_t() -> Translator {
    let prefs = use_prefs();
    let chosen = prefs.read().language;
    Translator::new(resolve_language(chosen.map(|l| l.as_str()), SYSTEM_LANGUAGES.iter().map(String::as_str)))
}
