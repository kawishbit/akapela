//! What travels with a Take, a Review save, and a Mix request.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::{boolean, int_between, number_between, object};
use crate::{Adjustments, BackingSource, Error, Result, StemLevels};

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
