//! What travels with a Take, a Review save, and a Mix request.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::{boolean, int_between, number_between, object};
use crate::{Adjustments, BackingSource, Error, NewTake, Result, StemLevels};

pub const LATENCY_NUDGE_MS_MIN: i64 = -5000;
pub const LATENCY_NUDGE_MS_MAX: i64 = 5000;
pub const GAIN_MIN: f64 = 0.0;
pub const GAIN_MAX: f64 = 2.0;

/// The metadata that comes with an uploaded Take.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeUploadMeta {
    /// Song position, in milliseconds, the Backing Track was at when the Take began.
    pub start_position_ms: i64,
    pub duration_ms: i64,
    pub adjustments: Adjustments,
    /// The Backing Source in force while singing, fixed on the Take forever.
    pub backing_source: BackingSource,
    /// The Stem Levels in force when recording started.
    pub stem_levels: StemLevels,
}

pub const INVALID_TAKE_META_MESSAGE: &str = "A Take needs a whole-number start position and duration in \
milliseconds, its Adjustments, a Backing Source, and Stem Levels from 0 to 1.";

impl TakeUploadMeta {
    pub fn parse(input: &Value) -> Result<TakeUploadMeta> {
        let invalid = || Error::invalid(INVALID_TAKE_META_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        let start = int_between(map.get("startPositionMs"), 0, i64::MAX).ok_or_else(invalid)?;
        let duration = int_between(map.get("durationMs"), 1, i64::MAX).ok_or_else(invalid)?;
        Ok(TakeUploadMeta {
            start_position_ms: start,
            duration_ms: duration,
            adjustments: Adjustments::parse(map.get("adjustments").unwrap_or(&Value::Null)).map_err(|_| invalid())?,
            backing_source: BackingSource::parse_value(map.get("backingSource").unwrap_or(&Value::Null))
                .map_err(|_| invalid())?,
            stem_levels: StemLevels::parse_optional(map.get("stemLevels")).map_err(|_| invalid())?,
        })
    }
}

impl NewTake {
    /// The Take as it is stored and uploaded: the dry vocal as 32-bit float
    /// WAV in the layout of every stored master, 44.1 kHz stereo (ADR 0005,
    /// 0006), and what travels with it. A Take with no audio is refused.
    pub fn encode(self) -> Result<(TakeUploadMeta, Vec<u8>)> {
        let audio = self.audio.to_backing_layout().map_err(Error::unexpected)?;
        let duration_ms = (audio.seconds() * 1000.0).round() as i64;
        if duration_ms < 1 {
            return Err(Error::invalid(INVALID_TAKE_META_MESSAGE));
        }
        let bytes = akapela_dsp::wav::to_bytes(&audio).map_err(|e| Error::unexpected(format!("WAV: {e}")))?;
        let meta = TakeUploadMeta {
            start_position_ms: (self.start_position_seconds.max(0.0) * 1000.0).round() as i64,
            duration_ms,
            adjustments: self.adjustments,
            backing_source: self.backing_source,
            stem_levels: self.stem_levels,
        };
        Ok((meta, bytes))
    }
}

/// What the Review screen saves on a Take. Tempo travels inside `adjustments`
/// but must equal the Take's own: it is locked. Stem Levels may be left out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeReviewUpdate {
    pub latency_nudge_ms: i64,
    pub vocal_gain: f64,
    pub backing_gain: f64,
    pub adjustments: Adjustments,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stem_levels: Option<StemLevels>,
}

pub const INVALID_TAKE_REVIEW_MESSAGE: &str = "A Take's review settings need a whole-number latency nudge from -5000 \
to 5000 milliseconds, vocal and backing gain from 0 to 2, Adjustments, and any Stem Levels from 0 to 1.";
pub const TAKE_TEMPO_LOCKED_MESSAGE: &str =
    "Tempo is locked to what this Take was sung to and cannot be changed on the Review screen.";

impl TakeReviewUpdate {
    pub fn parse(input: &Value) -> Result<TakeReviewUpdate> {
        let invalid = || Error::invalid(INVALID_TAKE_REVIEW_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        Ok(TakeReviewUpdate {
            latency_nudge_ms: int_between(map.get("latencyNudgeMs"), LATENCY_NUDGE_MS_MIN, LATENCY_NUDGE_MS_MAX)
                .ok_or_else(invalid)?,
            vocal_gain: number_between(map.get("vocalGain"), GAIN_MIN, GAIN_MAX).ok_or_else(invalid)?,
            backing_gain: number_between(map.get("backingGain"), GAIN_MIN, GAIN_MAX).ok_or_else(invalid)?,
            adjustments: Adjustments::parse(map.get("adjustments").unwrap_or(&Value::Null)).map_err(|_| invalid())?,
            stem_levels: match map.get("stemLevels") {
                None => None,
                Some(value) => Some(StemLevels::parse(value).map_err(|_| invalid())?),
            },
        })
    }
}

impl crate::Take {
    /// A Mix of exactly what the Take is saved with: the one-tap render.
    pub fn mix_request(&self, wav: bool) -> MixRequest {
        MixRequest {
            adjustments: self.adjustments,
            backing_source: self.backing_source,
            stem_levels: self.stem_levels,
            latency_nudge_ms: self.latency_nudge_ms,
            vocal_gain: self.vocal_gain,
            backing_gain: self.backing_gain,
            wav,
        }
    }
}

/// A render request. Pitch and linked may differ from the Take's own; tempo may not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixRequest {
    pub adjustments: Adjustments,
    /// May override the Take's own; `stems` is refused on a Track with no Stems.
    pub backing_source: BackingSource,
    pub stem_levels: StemLevels,
    pub latency_nudge_ms: i64,
    pub vocal_gain: f64,
    pub backing_gain: f64,
    /// Whether to also export a WAV alongside the MP3, which is always produced.
    pub wav: bool,
}

pub const INVALID_MIX_REQUEST_MESSAGE: &str = "A Mix request needs Adjustments, a Backing Source and any Stem Levels \
from 0 to 1, a whole-number latency nudge from -5000 to 5000 milliseconds, vocal and backing gain from 0 to 2, and \
whether to also render a WAV.";
pub const MIX_TEMPO_LOCKED_MESSAGE: &str =
    "A Mix is rendered at the tempo its Take was sung to and cannot request a different one.";

impl MixRequest {
    pub fn parse(input: &Value) -> Result<MixRequest> {
        let invalid = || Error::invalid(INVALID_MIX_REQUEST_MESSAGE);
        let map = object(input).ok_or_else(invalid)?;
        Ok(MixRequest {
            latency_nudge_ms: int_between(map.get("latencyNudgeMs"), LATENCY_NUDGE_MS_MIN, LATENCY_NUDGE_MS_MAX)
                .ok_or_else(invalid)?,
            vocal_gain: number_between(map.get("vocalGain"), GAIN_MIN, GAIN_MAX).ok_or_else(invalid)?,
            backing_gain: number_between(map.get("backingGain"), GAIN_MIN, GAIN_MAX).ok_or_else(invalid)?,
            wav: boolean(map.get("wav")).ok_or_else(invalid)?,
            adjustments: Adjustments::parse(map.get("adjustments").unwrap_or(&Value::Null)).map_err(|_| invalid())?,
            backing_source: BackingSource::parse_value(map.get("backingSource").unwrap_or(&Value::Null))
                .map_err(|_| invalid())?,
            stem_levels: StemLevels::parse_optional(map.get("stemLevels")).map_err(|_| invalid())?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn adjustments() -> Value {
        json!({ "pitchSemitones": 0, "tempoPercent": 100, "linked": false })
    }

    #[test]
    fn a_take_upload_needs_whole_positions_and_a_backing_source() {
        let meta = TakeUploadMeta::parse(&json!({
            "startPositionMs": 1200, "durationMs": 3000, "adjustments": adjustments(), "backingSource": "instrumental"
        }))
        .unwrap();
        assert_eq!(meta.backing_source, BackingSource::Stems);
        assert_eq!(meta.stem_levels, StemLevels::default());
        for bad in [
            json!({ "startPositionMs": -1, "durationMs": 3000, "adjustments": adjustments(), "backingSource": "original" }),
            json!({ "startPositionMs": 0, "durationMs": 0, "adjustments": adjustments(), "backingSource": "original" }),
            json!({ "startPositionMs": 0, "durationMs": 10, "adjustments": {}, "backingSource": "original" }),
            json!({ "startPositionMs": 0, "durationMs": 10, "adjustments": adjustments() }),
        ] {
            assert_eq!(TakeUploadMeta::parse(&bad).unwrap_err().message, INVALID_TAKE_META_MESSAGE, "{bad}");
        }
    }

    #[test]
    fn a_take_is_stored_as_float_stereo_at_the_masters_rate() {
        let frames = 48_000;
        let samples = (0..frames).map(|i| (i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin() * 0.5).collect();
        let take = NewTake {
            audio: crate::Audio { samples, sample_rate: 48_000, channels: 1 },
            start_position_seconds: 12.3456,
            adjustments: Adjustments::default(),
            backing_source: BackingSource::Original,
            stem_levels: StemLevels::default(),
        };
        let (meta, bytes) = take.encode().unwrap();
        assert_eq!((meta.start_position_ms, meta.duration_ms), (12_346, 1000));
        let stored = akapela_dsp::wav::read_bytes(&bytes).unwrap();
        assert_eq!((stored.sample_rate, stored.channels), (44_100, 2));
        assert!((stored.frames() as i64 - 44_100).abs() <= 1);
        // Four bytes a sample, two channels: float, not 16-bit PCM.
        assert!(bytes.len() >= stored.frames() * 2 * 4);
    }

    #[test]
    fn a_take_with_nothing_recorded_is_refused() {
        let take = NewTake {
            audio: crate::Audio { samples: Vec::new(), sample_rate: 48_000, channels: 1 },
            start_position_seconds: 0.0,
            adjustments: Adjustments::default(),
            backing_source: BackingSource::Original,
            stem_levels: StemLevels::default(),
        };
        assert!(take.encode().is_err());
    }

    #[test]
    fn a_review_save_holds_nudge_and_gains_to_their_ranges() {
        let update = TakeReviewUpdate::parse(&json!({
            "latencyNudgeMs": -120, "vocalGain": 1.5, "backingGain": 0, "adjustments": adjustments()
        }))
        .unwrap();
        assert_eq!((update.latency_nudge_ms, update.stem_levels), (-120, None));
        for (field, value) in [
            ("latencyNudgeMs", json!(5001)),
            ("latencyNudgeMs", json!(1.5)),
            ("vocalGain", json!(2.01)),
            ("backingGain", json!(-1)),
        ] {
            let mut input =
                json!({ "latencyNudgeMs": 0, "vocalGain": 1, "backingGain": 1, "adjustments": adjustments() });
            input[field] = value;
            assert_eq!(TakeReviewUpdate::parse(&input).unwrap_err().message, INVALID_TAKE_REVIEW_MESSAGE);
        }
    }

    #[test]
    fn a_mix_request_needs_to_say_whether_to_render_a_wav() {
        let base = json!({
            "latencyNudgeMs": 0, "vocalGain": 1, "backingGain": 1, "adjustments": adjustments(), "backingSource": "original"
        });
        assert_eq!(MixRequest::parse(&base).unwrap_err().message, INVALID_MIX_REQUEST_MESSAGE);
        let mut with_wav = base.clone();
        with_wav["wav"] = json!(true);
        assert!(MixRequest::parse(&with_wav).unwrap().wav);
    }
}
