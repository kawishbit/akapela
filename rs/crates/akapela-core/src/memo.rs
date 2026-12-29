//! Memos (#101): recordings with no Track behind them, kept dry, heard
//! through their Memo Sound, and trimmed by marks that never cut them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::{int_between, object};
use crate::{AudioFormat, Error, Job};

pub const PITCH_RANGE: i32 = 12;
pub const EQ_RANGE_DB: i32 = 12;
pub const HIGHPASS_MIN_HZ: i32 = akapela_dsp::tone::HIGHPASS_OFF_HZ;
pub const HIGHPASS_MAX_HZ: i32 = 400;
pub const LOWPASS_MIN_HZ: i32 = 2_000;
pub const LOWPASS_MAX_HZ: i32 = akapela_dsp::effects::LOWPASS_OFF_HZ;
pub const REVERB_MAX: i32 = 100;

pub const INVALID_MEMO_SOUND_MESSAGE: &str = "A Memo Sound is pitch from -12 to 12 semitones, three EQ bands from -12 to 12 dB, a high-pass from 20 to 400 Hz, a low-pass from 2000 to 20000 Hz, and reverb from 0 to 100, each with an on switch.";
pub const INVALID_MEMO_UPDATE_MESSAGE: &str =
    "A Memo change is any of a name, a note, a trim in whole milliseconds inside the Memo, and a Memo Sound.";
pub const INVALID_MEMO_META_MESSAGE: &str = "A new Memo needs a name, and may have a note.";
pub const MEMO_NAME_REQUIRED_MESSAGE: &str = "A Memo needs a name.";
pub const DUPLICATE_MEMO_PRESET_NAME_MESSAGE: &str = "A Memo Preset with that name already exists.";
pub const BUILT_IN_MEMO_PRESET_UNDELETABLE_MESSAGE: &str =
    "Built-in Memo Presets come with Akapela and can't be deleted.";
pub const INVALID_MEMO_PRESET_MESSAGE: &str = "A Memo Preset needs a name and a Memo Sound.";
pub const MEMO_NOT_EXPORTED_MESSAGE: &str = "This Memo has not been exported yet.";

/// What shapes a Memo's voice. Each group has its own switch, so turning one
/// off keeps where its sliders were.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoSound {
    pub pitch_on: bool,
    pub pitch_semitones: i32,
    pub eq_on: bool,
    pub low_db: i32,
    pub mid_db: i32,
    pub high_db: i32,
    pub filter_on: bool,
    pub highpass_hz: i32,
    pub lowpass_hz: i32,
    pub reverb_on: bool,
    pub reverb_amount: i32,
}

impl Default for MemoSound {
    /// Every group on and at rest: the voice as it was recorded.
    fn default() -> Self {
        MemoSound {
            pitch_on: true,
            pitch_semitones: 0,
            eq_on: true,
            low_db: 0,
            mid_db: 0,
            high_db: 0,
            filter_on: true,
            highpass_hz: HIGHPASS_MIN_HZ,
            lowpass_hz: LOWPASS_MAX_HZ,
            reverb_on: true,
            reverb_amount: 0,
        }
    }
}

impl MemoSound {
    /// A Memo Sound from a request body, every field required and in range.
    pub fn parse(input: &Value) -> Result<MemoSound, Error> {
        let invalid = || Error::invalid(INVALID_MEMO_SOUND_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        let flag = |name: &str| map.get(name).and_then(Value::as_bool).ok_or_else(invalid);
        let int = |name: &str, low: i32, high: i32| {
            int_between(map.get(name), low as i64, high as i64).map(|v| v as i32).ok_or_else(invalid)
        };
        Ok(MemoSound {
            pitch_on: flag("pitchOn")?,
            pitch_semitones: int("pitchSemitones", -PITCH_RANGE, PITCH_RANGE)?,
            eq_on: flag("eqOn")?,
            low_db: int("lowDb", -EQ_RANGE_DB, EQ_RANGE_DB)?,
            mid_db: int("midDb", -EQ_RANGE_DB, EQ_RANGE_DB)?,
            high_db: int("highDb", -EQ_RANGE_DB, EQ_RANGE_DB)?,
            filter_on: flag("filterOn")?,
            highpass_hz: int("highpassHz", HIGHPASS_MIN_HZ, HIGHPASS_MAX_HZ)?,
            lowpass_hz: int("lowpassHz", LOWPASS_MIN_HZ, LOWPASS_MAX_HZ)?,
            reverb_on: flag("reverbOn")?,
            reverb_amount: int("reverbAmount", 0, REVERB_MAX)?,
        })
    }

    /// Whether every value is in its range, as one read back from storage should be.
    pub fn is_valid(&self) -> bool {
        serde_json::to_value(self).is_ok_and(|value| MemoSound::parse(&value).is_ok())
    }

    /// What the engines and the export render take: a group switched off is at rest.
    pub fn settings(&self) -> akapela_dsp::MemoSettings {
        let tone = akapela_dsp::Tone {
            highpass_hz: if self.filter_on { self.highpass_hz } else { HIGHPASS_MIN_HZ },
            low_db: if self.eq_on { self.low_db } else { 0 },
            mid_db: if self.eq_on { self.mid_db } else { 0 },
            high_db: if self.eq_on { self.high_db } else { 0 },
        };
        let effects = akapela_dsp::Effects {
            reverb_amount: if self.reverb_on { self.reverb_amount } else { 0 },
            lowpass_hz: if self.filter_on { self.lowpass_hz } else { LOWPASS_MAX_HZ },
        };
        let semitones = if self.pitch_on { self.pitch_semitones as f64 } else { 0.0 };
        akapela_dsp::MemoSettings { stretch: akapela_dsp::Stretch { semitones, tempo: 1.0 }, tone, effects }
    }
}

/// A recording with no Track behind it. Its audio is kept as it was sung;
/// the trim and the Memo Sound only change how it plays and exports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Memo {
    pub id: String,
    pub name: String,
    pub note: String,
    pub duration_ms: i64,
    pub trim_start_ms: i64,
    /// `None` is the end of the recording.
    pub trim_end_ms: Option<i64>,
    pub sound: MemoSound,
    /// The format of the latest export asked for, and when it was written; `None` until one is.
    pub export_format: Option<AudioFormat>,
    pub exported_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Memo {
    /// Where the trim ends, in milliseconds.
    pub fn trim_end(&self) -> i64 {
        self.trim_end_ms.unwrap_or(self.duration_ms).min(self.duration_ms)
    }

    /// How long it plays and exports, trimmed.
    pub fn trimmed_ms(&self) -> i64 {
        (self.trim_end() - self.trim_start_ms).max(0)
    }
}

/// A Memo with its latest export Job, if it has one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoWithJob {
    #[serde(flatten)]
    pub memo: Memo,
    pub job: Option<Job>,
}

/// What travels with a new Memo's audio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoMeta {
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// The Memo Sound it was recorded with, heard while it was.
    #[serde(default)]
    pub sound: MemoSound,
}

impl MemoMeta {
    pub fn parse(input: &Value) -> Result<MemoMeta, Error> {
        let invalid = || Error::invalid(INVALID_MEMO_META_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        let name = map.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty());
        let note = match map.get("note") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(note)) => note.clone(),
            Some(_) => return Err(invalid()),
        };
        let sound = match map.get("sound") {
            None | Some(Value::Null) => MemoSound::default(),
            Some(sound) => MemoSound::parse(sound)?,
        };
        Ok(MemoMeta { name: name.ok_or_else(invalid)?.to_owned(), note, sound })
    }
}

/// A change to a Memo: any of its fields, the rest kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_start_ms: Option<i64>,
    /// `Some(None)` puts the end back at the end of the recording.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    pub trim_end_ms: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<MemoSound>,
}

mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<Option<i64>>, serializer: S) -> Result<S::Ok, S::Error> {
        value.flatten().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<i64>>, D::Error> {
        Ok(Some(Option::deserialize(deserializer)?))
    }
}

impl MemoUpdate {
    pub fn parse(input: &Value) -> Result<MemoUpdate, Error> {
        let invalid = || Error::invalid(INVALID_MEMO_UPDATE_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        let text = |name: &str| match map.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(invalid()),
        };
        let name = text("name")?;
        if name.as_deref().is_some_and(|name| name.trim().is_empty()) {
            return Err(Error::invalid(MEMO_NAME_REQUIRED_MESSAGE));
        }
        let trim_start_ms = match map.get("trimStartMs") {
            None => None,
            value => Some(int_between(value, 0, i64::MAX).ok_or_else(invalid)?),
        };
        let trim_end_ms = match map.get("trimEndMs") {
            None => None,
            Some(Value::Null) => Some(None),
            value => Some(Some(int_between(value, 0, i64::MAX).ok_or_else(invalid)?)),
        };
        let sound = match map.get("sound") {
            None => None,
            Some(sound) => Some(MemoSound::parse(sound)?),
        };
        let update = MemoUpdate {
            name: name.map(|n| n.trim().to_owned()),
            note: text("note")?,
            trim_start_ms,
            trim_end_ms,
            sound,
        };
        if update == MemoUpdate::default() {
            return Err(invalid());
        }
        Ok(update)
    }
}

/// A named Memo Sound. The built-ins ship with Akapela; the singer's own can go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoPreset {
    pub id: String,
    pub name: String,
    pub sound: MemoSound,
    pub built_in: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoPresetCreate {
    pub name: String,
    pub sound: MemoSound,
}

impl MemoPresetCreate {
    pub fn parse(input: &Value) -> Result<MemoPresetCreate, Error> {
        let invalid = || Error::invalid(INVALID_MEMO_PRESET_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        let name =
            map.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).ok_or_else(invalid)?;
        let sound = MemoSound::parse(map.get("sound").ok_or_else(invalid)?)?;
        Ok(MemoPresetCreate { name: name.to_owned(), sound })
    }
}

/// An export asked for: the singer's Audio Format unless they picked another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoExportRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<AudioFormat>,
}

impl MemoExportRequest {
    pub fn parse(input: &Value) -> Result<MemoExportRequest, Error> {
        match input.get("format") {
            None | Some(Value::Null) => Ok(MemoExportRequest { format: None }),
            Some(value) => value
                .as_str()
                .and_then(AudioFormat::parse)
                .map(|format| MemoExportRequest { format: Some(format) })
                .ok_or_else(|| Error::invalid(crate::INVALID_AUDIO_FORMAT_MESSAGE)),
        }
    }
}

/// Whether a Memo's name or note holds `query`, the way the list's search box reads it.
pub fn memo_matches(memo: &Memo, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || memo.name.to_lowercase().contains(&query) || memo.note.to_lowercase().contains(&query)
}

/// The file a Memo's export downloads as: its name, made safe for a file system.
pub fn memo_export_file_name(name: &str, format: AudioFormat) -> String {
    let safe: String =
        name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let safe = safe.trim().trim_matches('.').trim();
    format!("{}.{}", if safe.is_empty() { "Memo" } else { safe }, format.as_str())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sound_json() -> Value {
        serde_json::to_value(MemoSound::default()).unwrap()
    }

    #[test]
    fn a_memo_sound_reads_back_what_it_wrote_and_refuses_anything_out_of_range() {
        let sound =
            MemoSound { pitch_semitones: -5, low_db: 3, highpass_hz: 120, reverb_amount: 40, ..MemoSound::default() };
        assert_eq!(MemoSound::parse(&serde_json::to_value(sound).unwrap()).unwrap(), sound);
        for (field, value) in [
            ("pitchSemitones", json!(13)),
            ("lowDb", json!(-13)),
            ("highpassHz", json!(10)),
            ("lowpassHz", json!(1_000)),
            ("reverbAmount", json!(101)),
            ("eqOn", json!("yes")),
            ("midDb", json!(1.5)),
        ] {
            let mut body = sound_json();
            body[field] = value;
            assert!(MemoSound::parse(&body).is_err(), "{field}");
        }
        let mut missing = sound_json();
        missing.as_object_mut().unwrap().remove("reverbOn");
        assert!(MemoSound::parse(&missing).is_err());
    }

    #[test]
    fn a_group_switched_off_is_heard_at_rest() {
        let sound = MemoSound {
            pitch_on: false,
            pitch_semitones: 7,
            eq_on: false,
            low_db: 6,
            filter_on: false,
            highpass_hz: 300,
            lowpass_hz: 3_000,
            reverb_on: true,
            reverb_amount: 30,
            ..MemoSound::default()
        };
        let settings = sound.settings();
        assert_eq!(settings.stretch.semitones, 0.0);
        assert!(settings.tone.is_neutral());
        assert_eq!(settings.effects, akapela_dsp::Effects { reverb_amount: 30, lowpass_hz: LOWPASS_MAX_HZ });
        assert_eq!(MemoSound::default().settings(), akapela_dsp::MemoSettings::default());
    }

    #[test]
    fn a_new_memo_needs_a_name() {
        let meta = MemoMeta::parse(&json!({ "name": "  Tue 29 Dec, 21:04 " })).unwrap();
        assert_eq!(
            (meta.name.as_str(), meta.note.as_str(), meta.sound),
            ("Tue 29 Dec, 21:04", "", MemoSound::default())
        );
        assert!(MemoMeta::parse(&json!({ "name": " " })).is_err());
        assert!(MemoMeta::parse(&json!({ "name": "x", "note": 3 })).is_err());
    }

    #[test]
    fn an_update_names_what_changes_and_can_put_the_end_back() {
        let update = MemoUpdate::parse(&json!({ "name": " Hook idea ", "trimEndMs": null })).unwrap();
        assert_eq!(update.name.as_deref(), Some("Hook idea"));
        assert_eq!(update.trim_end_ms, Some(None));
        assert_eq!(MemoUpdate::parse(&json!({ "trimStartMs": 500 })).unwrap().trim_end_ms, None);
        assert!(MemoUpdate::parse(&json!({})).is_err());
        assert!(MemoUpdate::parse(&json!({ "name": "" })).is_err());
        assert!(MemoUpdate::parse(&json!({ "trimStartMs": -1 })).is_err());
        // What it writes, it reads.
        let written = serde_json::to_value(&update).unwrap();
        assert_eq!(written, json!({ "name": "Hook idea", "trimEndMs": null }));
        assert_eq!(MemoUpdate::parse(&written).unwrap(), update);
    }

    #[test]
    fn search_reads_the_name_and_the_note() {
        let memo = Memo {
            id: "m".into(),
            name: "Warm-up scales".into(),
            note: "Try the bridge in D".into(),
            duration_ms: 1_000,
            trim_start_ms: 0,
            trim_end_ms: None,
            sound: MemoSound::default(),
            export_format: None,
            exported_at: None,
            created_at: 0,
            updated_at: 0,
        };
        assert!(memo_matches(&memo, "warm"));
        assert!(memo_matches(&memo, "BRIDGE"));
        assert!(memo_matches(&memo, "  "));
        assert!(!memo_matches(&memo, "chorus"));
        assert_eq!(memo.trimmed_ms(), 1_000);
        assert_eq!(Memo { trim_start_ms: 200, trim_end_ms: Some(5_000), ..memo }.trimmed_ms(), 800);
    }

    #[test]
    fn an_export_is_named_for_its_memo() {
        assert_eq!(memo_export_file_name("Hook: take 2?", AudioFormat::Mp3), "Hook- take 2-.mp3");
        assert_eq!(memo_export_file_name(" .. ", AudioFormat::Wav), "Memo.wav");
    }
}
