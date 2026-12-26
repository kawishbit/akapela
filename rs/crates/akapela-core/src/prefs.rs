//! What belongs to one device and is never sent to a Server: the output
//! volume, Appearance, the latency nudge, the chosen microphone, the
//! Language, and where the window was. An App keeps them in a file in its
//! config directory; the Web App in browser storage. Reading never fails: a
//! missing or corrupt store, or one value in it, falls back to the default.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::Language;

/// Light, Dark, or whatever the system is set to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Light, Appearance::Dark, Appearance::System];

    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::System => "system",
        }
    }

    /// What is painted: the choice, or the system's own when left on System.
    pub fn resolve(self, system_prefers_light: bool) -> Appearance {
        match self {
            Appearance::System if system_prefers_light => Appearance::Light,
            Appearance::System => Appearance::Dark,
            chosen => chosen,
        }
    }
}

pub const VOLUME_MIN: f64 = 0.0;
pub const VOLUME_MAX: f64 = 1.0;
/// Unity: the Backing Track as loud as it is.
pub const DEFAULT_VOLUME: f64 = 1.0;

/// The volume held to the playable range, or the default when it isn't a usable number.
pub fn clamp_volume(value: f64) -> f64 {
    if value.is_finite() { value.clamp(VOLUME_MIN, VOLUME_MAX) } else { DEFAULT_VOLUME }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub const DEFAULT_WINDOW_SIZE: (f64, f64) = (1180.0, 820.0);
pub const MIN_WINDOW_SIZE: (f64, f64) = (720.0, 560.0);
/// How much of the window has to be on a display for it to count as reachable.
const VISIBLE_MARGIN: f64 = 80.0;

fn overlaps(bounds: &Bounds, area: &Bounds) -> bool {
    let width = (bounds.x + bounds.width).min(area.x + area.width) - bounds.x.max(area.x);
    let height = (bounds.y + bounds.height).min(area.y + area.height) - bounds.y.max(area.y);
    width >= VISIBLE_MARGIN && height >= VISIBLE_MARGIN
}

/// `size` centred in `area`, never starting off its top-left edge.
fn centred(area: &Bounds, (width, height): (f64, f64)) -> Bounds {
    let (width, height) = (width.min(area.width), height.min(area.height));
    Bounds {
        x: (area.x + (area.width - width) / 2.0).round(),
        y: (area.y + (area.height - height) / 2.0).round(),
        width,
        height,
    }
}

/// Where the window opens: where it was, if enough of that is on a display
/// attached now, and otherwise a default window centred on the primary
/// display, `displays[0]`, keeping the size the singer chose.
pub fn restore_bounds(saved: Option<Bounds>, displays: &[Bounds]) -> Bounds {
    let primary = displays.first().copied().unwrap_or(Bounds {
        x: 0.0,
        y: 0.0,
        width: DEFAULT_WINDOW_SIZE.0,
        height: DEFAULT_WINDOW_SIZE.1,
    });
    let Some(saved) = saved.filter(|b| {
        b.x.is_finite() && b.y.is_finite() && b.width >= MIN_WINDOW_SIZE.0 && b.height >= MIN_WINDOW_SIZE.1
    }) else {
        return centred(&primary, DEFAULT_WINDOW_SIZE);
    };
    if displays.iter().any(|display| overlaps(&saved, display)) {
        saved
    } else {
        centred(&primary, (saved.width, saved.height))
    }
}

/// Every preference one device keeps.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePrefs {
    pub volume: f64,
    pub appearance: Appearance,
    /// The latency nudge a new Take's Review starts from, in milliseconds.
    pub latency_nudge_ms: i64,
    /// The microphone last chosen, by the id the platform knows it by.
    pub microphone: Option<String>,
    /// `None` until the singer picks one, which follows the system's.
    #[serde(serialize_with = "language_code")]
    pub language: Option<Language>,
    pub window: Option<Bounds>,
    /// How the Library lays its Tracks out, and in what order.
    pub library_view: crate::library_view::LibraryView,
    pub library_sort: crate::library_view::LibrarySort,
}

fn language_code<S: serde::Serializer>(language: &Option<Language>, serializer: S) -> Result<S::Ok, S::Error> {
    language.map(Language::as_str).serialize(serializer)
}

impl Default for DevicePrefs {
    fn default() -> Self {
        DevicePrefs {
            volume: DEFAULT_VOLUME,
            appearance: Appearance::default(),
            latency_nudge_ms: 0,
            microphone: None,
            language: None,
            window: None,
            library_view: Default::default(),
            library_sort: Default::default(),
        }
    }
}

impl DevicePrefs {
    /// Preferences from what a store held. Anything unreadable, as a whole or
    /// one value at a time, is the default instead.
    pub fn from_json(text: &str) -> DevicePrefs {
        let Ok(Value::Object(stored)) = serde_json::from_str::<Value>(text) else {
            return DevicePrefs::default();
        };
        let defaults = DevicePrefs::default();
        let field = |key: &str| stored.get(key);
        DevicePrefs {
            volume: field("volume").and_then(Value::as_f64).map_or(defaults.volume, clamp_volume),
            appearance: field("appearance")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or(defaults.appearance),
            latency_nudge_ms: field("latencyNudgeMs")
                .and_then(Value::as_i64)
                .map_or(0, |nudge| nudge.clamp(crate::LATENCY_NUDGE_MS_MIN, crate::LATENCY_NUDGE_MS_MAX)),
            microphone: field("microphone").and_then(Value::as_str).map(str::to_owned),
            language: field("language").and_then(Value::as_str).and_then(Language::parse),
            window: field("window").and_then(|value| serde_json::from_value(value.clone()).ok()),
            library_view: field("libraryView")
                .and_then(Value::as_str)
                .map_or(defaults.library_view, crate::library_view::LibraryView::parse),
            library_sort: field("librarySort")
                .and_then(Value::as_str)
                .map_or(defaults.library_sort, crate::library_view::LibrarySort::parse),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preferences always serialize")
    }
}

/// The preferences file of an App.
#[cfg(feature = "local")]
pub struct PrefsFile {
    path: std::path::PathBuf,
}

#[cfg(feature = "local")]
impl PrefsFile {
    pub const FILE_NAME: &str = "preferences.json";

    /// The file in `config_dir`.
    pub fn in_dir(config_dir: impl AsRef<std::path::Path>) -> PrefsFile {
        PrefsFile { path: config_dir.as_ref().join(Self::FILE_NAME) }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// What the file holds, or the defaults.
    pub fn load(&self) -> DevicePrefs {
        std::fs::read_to_string(&self.path).map(|text| DevicePrefs::from_json(&text)).unwrap_or_default()
    }

    /// Writes the file, through a temporary one so a crash mid-write never
    /// leaves half a file. A write that fails is only logged: the choice
    /// just won't stick.
    pub fn save(&self, prefs: &DevicePrefs) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let temporary = self.path.with_extension("json.tmp");
            std::fs::write(&temporary, prefs.to_json())?;
            std::fs::rename(&temporary, &self.path)
        };
        if let Err(error) = write() {
            eprintln!("Could not save the preferences to {}: {error}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_stays_playable() {
        assert_eq!(clamp_volume(0.5), 0.5);
        assert_eq!(clamp_volume(-1.0), 0.0);
        assert_eq!(clamp_volume(3.0), 1.0);
        assert_eq!(clamp_volume(f64::NAN), DEFAULT_VOLUME);
    }

    #[test]
    fn appearance_follows_the_system_until_chosen() {
        assert_eq!(Appearance::System.resolve(true), Appearance::Light);
        assert_eq!(Appearance::System.resolve(false), Appearance::Dark);
        assert_eq!(Appearance::Dark.resolve(true), Appearance::Dark);
    }

    #[test]
    fn preferences_round_trip_and_bad_values_fall_back_one_at_a_time() {
        let prefs = DevicePrefs {
            volume: 0.4,
            appearance: Appearance::Light,
            latency_nudge_ms: -120,
            microphone: Some("USB mic".into()),
            language: Some(Language::Id),
            window: Some(Bounds { x: 10.0, y: 20.0, width: 900.0, height: 700.0 }),
            library_view: crate::library_view::LibraryView::List,
            library_sort: crate::library_view::LibrarySort::Az,
        };
        assert_eq!(DevicePrefs::from_json(&prefs.to_json()), prefs);
        assert_eq!(DevicePrefs::from_json("not json"), DevicePrefs::default());
        assert_eq!(DevicePrefs::from_json("[1, 2]"), DevicePrefs::default());
        let mixed = DevicePrefs::from_json(
            r#"{ "volume": 9, "appearance": "purple", "language": "fr", "latencyNudgeMs": 99999, "microphone": "Mic", "libraryView": "table" }"#,
        );
        assert_eq!(
            mixed,
            DevicePrefs {
                volume: 1.0,
                latency_nudge_ms: 5000,
                microphone: Some("Mic".into()),
                ..DevicePrefs::default()
            }
        );
    }

    #[test]
    fn a_missing_or_corrupt_file_reads_as_the_defaults_and_a_saved_one_survives() {
        let dir = tempfile::tempdir().unwrap();
        let file = PrefsFile::in_dir(dir.path().join("config"));
        assert_eq!(file.load(), DevicePrefs::default());
        let prefs = DevicePrefs { volume: 0.25, ..DevicePrefs::default() };
        file.save(&prefs);
        assert_eq!(PrefsFile::in_dir(dir.path().join("config")).load(), prefs);
        std::fs::write(file.path(), "{ half a fi").unwrap();
        assert_eq!(file.load(), DevicePrefs::default());
    }

    const PRIMARY: Bounds = Bounds { x: 0.0, y: 0.0, width: 1920.0, height: 1080.0 };
    const SECOND: Bounds = Bounds { x: 1920.0, y: 0.0, width: 1920.0, height: 1080.0 };

    #[test]
    fn a_window_opens_where_it_was_when_that_is_still_on_a_display() {
        let saved = Bounds { x: 2000.0, y: 100.0, width: 1000.0, height: 700.0 };
        assert_eq!(restore_bounds(Some(saved), &[PRIMARY, SECOND]), saved);
    }

    #[test]
    fn a_window_from_an_unplugged_display_comes_back_centred_keeping_its_size() {
        let saved = Bounds { x: 2000.0, y: 100.0, width: 1000.0, height: 700.0 };
        assert_eq!(
            restore_bounds(Some(saved), &[PRIMARY]),
            Bounds { x: 460.0, y: 190.0, width: 1000.0, height: 700.0 }
        );
    }

    #[test]
    fn nothing_usable_saved_opens_the_default_window_centred() {
        let centred = Bounds { x: 370.0, y: 130.0, width: 1180.0, height: 820.0 };
        assert_eq!(restore_bounds(None, &[PRIMARY]), centred);
        let tiny = Bounds { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        assert_eq!(restore_bounds(Some(tiny), &[PRIMARY]), centred);
        let small = Bounds { x: 0.0, y: 0.0, width: 800.0, height: 600.0 };
        assert_eq!(restore_bounds(None, &[small]), Bounds { x: 0.0, y: 0.0, width: 800.0, height: 600.0 });
        // A window just barely on screen, less than the margin, is not reachable.
        let edge = Bounds { x: 1900.0, y: 0.0, width: 800.0, height: 600.0 };
        assert_eq!(restore_bounds(Some(edge), &[PRIMARY]).x, 560.0);
    }
}
