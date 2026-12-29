//! Smaller pieces of the domain: Presets, Jobs, Separation choices, and the
//! settings row.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::adjustments::{
    LOWPASS_HZ_MAX, LOWPASS_HZ_MIN, PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN, REVERB_AMOUNT_MAX, REVERB_AMOUNT_MIN,
    TEMPO_PERCENT_MAX, TEMPO_PERCENT_MIN,
};
use crate::parse::{boolean, int_between};
use crate::track::text_enum;
use crate::{Adjustments, AudioFormat, EffectsTarget, Error, LyricsProviderName, Result};

/// A named bundle of Adjustments, one tap to apply. It carries nothing
/// Track-specific, so applying one to any Track does what its name says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub pitch_semitones: i32,
    pub tempo_percent: i32,
    pub linked: bool,
    pub reverb_amount: i32,
    pub lowpass_hz: i32,
    /// Ships with the app, and cannot be deleted.
    pub built_in: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Preset {
    /// The Adjustments a Preset carries. The Effects Target isn't one of them:
    /// there is no Take in sight when a Preset is applied.
    pub fn adjustments(&self) -> Adjustments {
        Adjustments {
            pitch_semitones: self.pitch_semitones,
            tempo_percent: self.tempo_percent,
            linked: self.linked,
            reverb_amount: self.reverb_amount,
            lowpass_hz: self.lowpass_hz,
            effects_target: EffectsTarget::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetCreate {
    pub name: String,
    pub adjustments: Adjustments,
}

pub const PRESET_NAME_MAX_LENGTH: usize = 60;
pub const INVALID_PRESET_MESSAGE: &str = "A Preset needs a name up to 60 characters, a whole-number pitch from -12 \
to 12 semitones, a whole-number tempo from 50 to 150 percent, a linked flag, a whole-number reverb amount from 0 to \
100, and a whole-number low-pass cutoff from 200 to 20000 Hz.";
pub const DUPLICATE_PRESET_NAME_MESSAGE: &str = "A Preset with this name already exists.";
pub const BUILT_IN_PRESET_UNDELETABLE_MESSAGE: &str = "This Preset ships with the app and cannot be deleted.";

impl PresetCreate {
    pub fn parse(input: &Value) -> Result<PresetCreate> {
        let invalid = || Error::invalid(INVALID_PRESET_MESSAGE);
        let name = input.get("name").and_then(Value::as_str).ok_or_else(invalid)?;
        if name.trim().is_empty() || name.chars().count() > PRESET_NAME_MAX_LENGTH {
            return Err(invalid());
        }
        let empty = Value::Object(Default::default());
        let adjustments = match input.get("adjustments") {
            None | Some(Value::Null) => &empty,
            Some(value) => value,
        };
        let field = |key, min, max| int_between(adjustments.get(key), min, max).ok_or_else(invalid);
        Ok(PresetCreate {
            name: name.trim().to_owned(),
            adjustments: Adjustments {
                pitch_semitones: field("pitchSemitones", PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX)? as i32,
                tempo_percent: field("tempoPercent", TEMPO_PERCENT_MIN, TEMPO_PERCENT_MAX)? as i32,
                linked: boolean(adjustments.get("linked")).ok_or_else(invalid)?,
                reverb_amount: field("reverbAmount", REVERB_AMOUNT_MIN, REVERB_AMOUNT_MAX)? as i32,
                lowpass_hz: field("lowpassHz", LOWPASS_HZ_MIN, LOWPASS_HZ_MAX)? as i32,
                effects_target: EffectsTarget::default(),
            },
        })
    }
}

text_enum!(JobType { Noop = "noop", Import = "import", Render = "render", Separate = "separate", ExportMemo = "exportMemo" });
text_enum!(
    /// `succeeded`, `failed` and `cancelled` are terminal. `cancelled` means the
    /// singer stopped it, and what it was working on was put back as it was.
    JobState { Queued = "queued", Running = "running", Succeeded = "succeeded", Failed = "failed", Cancelled = "cancelled" }
);
text_enum!(
    /// What a Job's `detail` holds: a token the UI puts into words. Rows written
    /// before the tokens hold English, shown as it is.
    JobDetail { DownloadingModel = "downloadingModel", FinishedOnCpu = "finishedOnCpu" }
);

impl JobState {
    pub fn is_finished(self) -> bool {
        matches!(self, JobState::Succeeded | JobState::Failed | JobState::Cancelled)
    }
}

text_enum!(
    /// The Separation Models a singer can choose from. Null on older rows reads
    /// as `Inst_Main`, the only one there was.
    SeparationModel {
        InstMain = "Inst_Main",
        InstHq3 = "Inst_HQ_3",
        InstHq4 = "Inst_HQ_4",
        InstHq5 = "Inst_HQ_5",
        KimInst = "Kim_Inst",
        KimVocal2 = "Kim_Vocal_2",
        VocFt = "Voc_FT",
        Karaoke2 = "Karaoke_2",
    }
);

// `text_enum!` makes the enum, so its default can't be a derive.
#[allow(clippy::derivable_impls)]
impl Default for SeparationModel {
    fn default() -> Self {
        SeparationModel::InstMain
    }
}

pub const INVALID_SEPARATION_MODEL_MESSAGE: &str = "A Separation Model is one of Inst_Main, Inst_HQ_3, Inst_HQ_4, Inst_HQ_5, Kim_Inst, Kim_Vocal_2, Voc_FT, Karaoke_2.";

/// All cores but one, so whatever else the machine does always has one. Never
/// less than one, or a one-core machine could never separate.
pub fn default_cpu_cores(host_cores: u32) -> u32 {
    host_cores.saturating_sub(1).max(1)
}

/// The cores a Separation actually gets: the singer's choice or the default,
/// clamped to this machine. A larger saved choice is kept and only clamped
/// when read, so it comes back if the hardware does.
pub fn cpu_cores_for(chosen: Option<u32>, host_cores: u32) -> u32 {
    let cores = host_cores.max(1);
    cores.min(chosen.unwrap_or_else(|| default_cpu_cores(cores)).max(1))
}

/// A CPU cores choice as the API receives it: a whole number from one to this
/// machine's core count. `None` for anything else.
pub fn parse_cpu_cores(value: &Value, host_cores: u32) -> Option<u32> {
    int_between(Some(value), 1, host_cores as i64).map(|cores| cores as u32)
}

pub fn invalid_cpu_cores_message(host_cores: u32) -> String {
    if host_cores == 1 {
        "This server has one core, so CPU cores can only be 1.".into()
    } else {
        format!("CPU cores is a whole number from 1 to {host_cores}.")
    }
}

/// The one settings row: the choices that apply to the whole library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub default_lyrics_provider: LyricsProviderName,
    pub mic_processing_default: bool,
    pub monitoring_default: bool,
    /// `None` until the singer chooses, which reads as all cores but one.
    pub cpu_cores: Option<u32>,
    /// `None` reads as `Inst_Main`.
    pub separation_model: Option<SeparationModel>,
    pub audio_format: AudioFormat,
    pub hardware_acceleration: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            default_lyrics_provider: LyricsProviderName::default(),
            mic_processing_default: false,
            monitoring_default: false,
            cpu_cores: None,
            separation_model: None,
            audio_format: AudioFormat::default(),
            hardware_acceleration: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_preset_needs_a_short_name_and_every_adjustment() {
        let create = PresetCreate::parse(&json!({
            "name": "  Late night ",
            "adjustments": { "pitchSemitones": -2, "tempoPercent": 90, "linked": false, "reverbAmount": 30, "lowpassHz": 9000, "effectsTarget": "vocal" }
        }))
        .unwrap();
        assert_eq!(create.name, "Late night");
        assert_eq!(create.adjustments.effects_target, EffectsTarget::Backing, "a Preset never carries a target");
        for bad in [
            json!({ "name": "", "adjustments": {} }),
            json!({ "name": "x".repeat(61), "adjustments": { "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "reverbAmount": 0, "lowpassHz": 20000 } }),
            json!({ "name": "A", "adjustments": { "pitchSemitones": 0, "tempoPercent": 100, "linked": false, "lowpassHz": 20000 } }),
            json!({ "name": "A" }),
        ] {
            assert_eq!(PresetCreate::parse(&bad).unwrap_err().message, INVALID_PRESET_MESSAGE);
        }
    }

    #[test]
    fn cpu_cores_default_to_all_but_one_and_are_clamped_when_read() {
        assert_eq!(default_cpu_cores(8), 7);
        assert_eq!(default_cpu_cores(1), 1);
        assert_eq!(cpu_cores_for(None, 8), 7);
        assert_eq!(cpu_cores_for(Some(16), 8), 8);
        assert_eq!(cpu_cores_for(Some(3), 8), 3);
        assert_eq!(cpu_cores_for(Some(0), 0), 1);
        assert_eq!(parse_cpu_cores(&json!(4), 8), Some(4));
        assert_eq!(parse_cpu_cores(&json!(9), 8), None);
        assert_eq!(parse_cpu_cores(&json!(2.5), 8), None);
        assert_eq!(invalid_cpu_cores_message(1), "This server has one core, so CPU cores can only be 1.");
    }

    #[test]
    fn separation_models_keep_their_catalog_names() {
        assert_eq!(SeparationModel::ALL.len(), 8);
        assert_eq!(SeparationModel::parse("Kim_Vocal_2"), Some(SeparationModel::KimVocal2));
        assert_eq!(serde_json::to_value(SeparationModel::Karaoke2).unwrap(), json!("Karaoke_2"));
    }
}
