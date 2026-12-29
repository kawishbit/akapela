//! The settings as Settings reads them: what the singer has chosen for the
//! whole Akapela, and the machine they are choosing for, which is the one
//! Akapela runs on and may not be the one looking at the page.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::int_between;
use crate::{
    AudioFormat, Error, INVALID_AUDIO_FORMAT_MESSAGE, INVALID_SEPARATION_MODEL_MESSAGE, LyricsProviderName,
    SeparationModel, invalid_cpu_cores_message,
};

/// The machine hosting this Akapela, which every Separation choice describes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hardware {
    pub cores: u32,
    /// The GPU backend a Separation can use here, as Settings names it.
    pub gpu: Option<String>,
}

impl Hardware {
    /// This machine. The GPU checks come with the Separation slice; until
    /// then nothing is found, and the hardware acceleration switch stays hidden.
    pub fn detect() -> Hardware {
        let cores = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1);
        Hardware { cores, gpu: None }
    }
}

impl SeparationModel {
    /// The file its weights download as, and are cached under.
    pub fn file_name(self) -> &'static str {
        match self {
            SeparationModel::InstMain => "UVR-MDX-NET-Inst_Main.onnx",
            SeparationModel::InstHq3 => "UVR-MDX-NET-Inst_HQ_3.onnx",
            SeparationModel::InstHq4 => "UVR-MDX-NET-Inst_HQ_4.onnx",
            SeparationModel::InstHq5 => "UVR-MDX-NET-Inst_HQ_5.onnx",
            SeparationModel::KimInst => "Kim_Inst.onnx",
            SeparationModel::KimVocal2 => "Kim_Vocal_2.onnx",
            SeparationModel::VocFt => "UVR-MDX-NET-Voc_FT.onnx",
            SeparationModel::Karaoke2 => "UVR_MDXNET_KARA_2.onnx",
        }
    }

    /// How fast it runs and how much of the singer it takes out, each out of 3,
    /// as Settings draws them beside its name.
    pub fn scales(self) -> ModelScales {
        let (speed, vocal_removal) = match self {
            SeparationModel::InstMain => (3, 2),
            SeparationModel::InstHq3
            | SeparationModel::KimInst
            | SeparationModel::KimVocal2
            | SeparationModel::VocFt => (1, 3),
            SeparationModel::InstHq4 | SeparationModel::InstHq5 => (2, 3),
            SeparationModel::Karaoke2 => (3, 1),
        };
        ModelScales { speed, vocal_removal }
    }

    /// Whether Settings marks it as the one to start with.
    pub fn is_recommended(self) -> bool {
        self == SeparationModel::InstMain
    }

    /// The file's size, which Settings shows on a model not yet downloaded.
    pub fn download_bytes(self) -> u64 {
        match self {
            SeparationModel::InstMain | SeparationModel::Karaoke2 => 52_786_726,
            SeparationModel::InstHq3 | SeparationModel::KimInst | SeparationModel::KimVocal2 => 66_759_214,
            SeparationModel::InstHq4 | SeparationModel::InstHq5 => 59_074_342,
            SeparationModel::VocFt => 66_762_490,
        }
    }
}

/// A Separation Model's speed and vocal removal, each from 1 to 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelScales {
    pub speed: u8,
    pub vocal_removal: u8,
}

/// One Separation Model on offer, and whether it is on this machine already.
/// None ships with Akapela; each downloads the first time a Separation needs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeparationModelInfo {
    pub name: SeparationModel,
    pub downloaded: bool,
    pub download_bytes: u64,
}

/// Everything Settings shows that the Server keeps, for every device on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub default_lyrics_provider: LyricsProviderName,
    /// Every Lyrics Provider a Track can be set to here, in the order they are shown.
    pub lyrics_providers: Vec<LyricsProviderName>,
    /// Whether a new recording session starts with echo cancellation, noise suppression, and auto gain on.
    pub mic_processing_default: bool,
    /// Whether a new recording session starts with Monitoring on.
    pub monitoring_default: bool,
    /// Whether Settings may replace this Akapela's yt-dlp.
    pub yt_dlp_updatable: bool,
    /// The Separation Model a Separation is asked for with unless it names another.
    pub separation_model: SeparationModel,
    pub separation_models: Vec<SeparationModelInfo>,
    /// What a Backing Track master or Stem written from now on is stored as.
    pub audio_format: AudioFormat,
    pub audio_formats: Vec<AudioFormat>,
    /// How many cores a Separation may use: the choice, or all but one, clamped to this machine.
    pub cpu_cores: u32,
    pub hardware: Hardware,
    /// Whether a Separation runs on the GPU; only meaningful when there is one.
    pub hardware_acceleration: bool,
}

impl Default for AppSettings {
    /// What a page shows before the Server has answered.
    fn default() -> Self {
        AppSettings {
            default_lyrics_provider: LyricsProviderName::default(),
            lyrics_providers: vec![LyricsProviderName::default(), LyricsProviderName::Manual],
            mic_processing_default: false,
            monitoring_default: false,
            yt_dlp_updatable: false,
            separation_model: SeparationModel::default(),
            separation_models: Vec::new(),
            audio_format: AudioFormat::default(),
            audio_formats: vec![AudioFormat::default()],
            cpu_cores: 1,
            hardware: Hardware { cores: 1, gpu: None },
            hardware_acceleration: true,
        }
    }
}

/// What a singer may change; any subset, so one control is saved without resending the others.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChanges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_lyrics_provider: Option<LyricsProviderName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_processing_default: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitoring_default: Option<bool>,
    /// Checked against the host's cores where the change is saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_cores: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separation_model: Option<SeparationModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_format: Option<AudioFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_acceleration: Option<bool>,
}

pub const NOTHING_TO_SAVE_MESSAGE: &str = "Nothing to save.";

fn flag(body: &Value, field: &str, message: &str) -> Result<Option<bool>, Error> {
    match body.get(field) {
        None => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(_) => Err(Error::invalid(message)),
    }
}

impl SettingsChanges {
    /// A `PUT /api/settings` body. Each field is optional, but something must
    /// be there; a field of the wrong kind refuses the whole body.
    pub fn parse(body: &Value) -> Result<SettingsChanges, Error> {
        let default_lyrics_provider = match body.get("defaultLyricsProvider") {
            None => None,
            Some(value) => Some(LyricsProviderName::parse_value(value)?),
        };
        let cpu_cores = match body.get("cpuCores") {
            None => None,
            // The host's core count is checked where the change is saved.
            Some(value) => Some(
                int_between(Some(value), i64::MIN, i64::MAX)
                    .ok_or_else(|| Error::invalid("CPU cores is a whole number."))?,
            ),
        };
        let separation_model = match body.get("separationModel") {
            None => None,
            Some(value) => Some(
                value
                    .as_str()
                    .and_then(SeparationModel::parse)
                    .ok_or_else(|| Error::invalid(INVALID_SEPARATION_MODEL_MESSAGE))?,
            ),
        };
        let audio_format = match body.get("audioFormat") {
            None => None,
            Some(value) => Some(
                value
                    .as_str()
                    .and_then(AudioFormat::parse)
                    .ok_or_else(|| Error::invalid(INVALID_AUDIO_FORMAT_MESSAGE))?,
            ),
        };
        let changes = SettingsChanges {
            default_lyrics_provider,
            mic_processing_default: flag(
                body,
                "micProcessingDefault",
                "The microphone processing default is true or false.",
            )?,
            monitoring_default: flag(body, "monitoringDefault", "The Monitoring default is true or false.")?,
            cpu_cores,
            separation_model,
            audio_format,
            hardware_acceleration: flag(body, "hardwareAcceleration", "Hardware acceleration is true or false.")?,
        };
        if changes == SettingsChanges::default() {
            return Err(Error::invalid(NOTHING_TO_SAVE_MESSAGE));
        }
        Ok(changes)
    }

    /// The CPU cores asked for, checked against a machine with `host_cores`.
    pub fn checked_cpu_cores(&self, host_cores: u32) -> Result<Option<u32>, Error> {
        match self.cpu_cores {
            None => Ok(None),
            Some(cores) if (1..=host_cores as i64).contains(&cores) => Ok(Some(cores as u32)),
            Some(_) => Err(Error::invalid(invalid_cpu_cores_message(host_cores))),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_any_subset_of_the_choices() {
        let changes = SettingsChanges::parse(&json!({ "micProcessingDefault": true })).unwrap();
        assert_eq!(changes, SettingsChanges { mic_processing_default: Some(true), ..Default::default() });
        let changes = SettingsChanges::parse(&json!({
            "defaultLyricsProvider": "genius",
            "cpuCores": 2,
            "separationModel": "Inst_HQ_4",
            "audioFormat": "flac",
            "hardwareAcceleration": false,
            "monitoringDefault": true,
        }))
        .unwrap();
        assert_eq!(changes.default_lyrics_provider, Some(LyricsProviderName::Genius));
        assert_eq!(changes.cpu_cores, Some(2));
        assert_eq!(changes.separation_model, Some(SeparationModel::InstHq4));
        assert_eq!(changes.audio_format, Some(AudioFormat::Flac));
        assert_eq!((changes.hardware_acceleration, changes.monitoring_default), (Some(false), Some(true)));
    }

    #[test]
    fn refuses_nothing_and_anything_of_the_wrong_kind() {
        assert_eq!(SettingsChanges::parse(&json!({})).unwrap_err().message, NOTHING_TO_SAVE_MESSAGE);
        for bad in [
            json!({ "micProcessingDefault": "on" }),
            json!({ "monitoringDefault": 1 }),
            json!({ "hardwareAcceleration": "no" }),
            json!({ "cpuCores": 2.5 }),
            json!({ "cpuCores": "4" }),
            json!({ "separationModel": "Inst_HQ_9" }),
            json!({ "audioFormat": "FLAC" }),
            json!({ "audioFormat": "ogg" }),
            json!({ "audioFormat": 1 }),
            json!({ "defaultLyricsProvider": "spotify" }),
        ] {
            assert!(SettingsChanges::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn checks_the_cores_against_the_machine() {
        let ask = |cores: i64| SettingsChanges { cpu_cores: Some(cores), ..Default::default() };
        assert_eq!(ask(1).checked_cpu_cores(8).unwrap(), Some(1));
        assert_eq!(ask(8).checked_cpu_cores(8).unwrap(), Some(8));
        for bad in [0, 9, -1] {
            assert!(ask(bad).checked_cpu_cores(8).is_err());
        }
        assert_eq!(SettingsChanges::default().checked_cpu_cores(8).unwrap(), None);
    }

    #[test]
    fn every_model_has_scales_out_of_three_and_one_is_recommended() {
        for model in SeparationModel::ALL {
            let scales = model.scales();
            assert!((1..=3).contains(&scales.speed) && (1..=3).contains(&scales.vocal_removal));
        }
        assert_eq!(SeparationModel::Karaoke2.scales(), ModelScales { speed: 3, vocal_removal: 1 });
        assert_eq!(SeparationModel::ALL.iter().filter(|model| model.is_recommended()).count(), 1);
    }
}
