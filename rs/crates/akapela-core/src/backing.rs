//! Backing Source, Stems and Stem Levels: which of a Track's audio files its
//! Backing Track is taken from, and how the two Stems are blended.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::{number_between, object};
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackingSource {
    /// The audio the import produced, never overwritten. What a Track sings
    /// over until a Separation succeeds.
    #[default]
    Original,
    /// The two Stems, blended at the Stem Levels.
    Stems,
}

pub const INVALID_BACKING_SOURCE_MESSAGE: &str = "A Backing Source is either original or stems.";
pub const NO_STEMS_MESSAGE: &str = "This Track has no Stems to sing over. Separate it first.";

impl BackingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            BackingSource::Original => "original",
            BackingSource::Stems => "stems",
        }
    }

    /// Turns untrusted text into a Backing Source. `instrumental`, its name
    /// before Stem Levels, is exactly `stems` at the default levels.
    pub fn parse(input: &str) -> Result<BackingSource> {
        match input {
            "original" => Ok(BackingSource::Original),
            "stems" | "instrumental" => Ok(BackingSource::Stems),
            _ => Err(Error::invalid(INVALID_BACKING_SOURCE_MESSAGE)),
        }
    }

    pub fn parse_value(input: &Value) -> Result<BackingSource> {
        BackingSource::parse(input.as_str().unwrap_or(""))
    }
}

/// The two Stems a Separation writes. The Vocals Stem is heard as the Guide Vocal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stem {
    Instrumental,
    Vocals,
}

pub const INVALID_STEM_MESSAGE: &str = "A Stem is either instrumental or vocals.";

impl Stem {
    pub fn as_str(self) -> &'static str {
        match self {
            Stem::Instrumental => "instrumental",
            Stem::Vocals => "vocals",
        }
    }

    pub fn parse(input: &str) -> Result<Stem> {
        match input {
            "instrumental" => Ok(Stem::Instrumental),
            "vocals" => Ok(Stem::Vocals),
            _ => Err(Error::invalid(INVALID_STEM_MESSAGE)),
        }
    }
}

/// How loud each Stem is, as a linear gain from 0 (silent) to 1 (as
/// separated). Never above 1: boosting a Stem boosts its artefacts with it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StemLevels {
    pub guide_vocal: f64,
    pub instrumental: f64,
}

/// No Guide Vocal, the whole Instrumental: what `stems` sounded like before levels.
impl Default for StemLevels {
    fn default() -> Self {
        StemLevels { guide_vocal: 0.0, instrumental: 1.0 }
    }
}

pub const INVALID_STEM_LEVELS_MESSAGE: &str =
    "Stem Levels need a Guide Vocal and an Instrumental level, each from 0 to 1.";

impl StemLevels {
    pub fn parse(input: &Value) -> Result<StemLevels> {
        let parsed = object(input).and_then(|map| {
            Some(StemLevels {
                guide_vocal: number_between(map.get("guideVocal"), 0.0, 1.0)?,
                instrumental: number_between(map.get("instrumental"), 0.0, 1.0)?,
            })
        });
        parsed.ok_or_else(|| Error::invalid(INVALID_STEM_LEVELS_MESSAGE))
    }

    /// Stem Levels from a request that may predate them, which meant the
    /// default ones; anything that is there is held to the range.
    pub fn parse_optional(input: Option<&Value>) -> Result<StemLevels> {
        match input {
            None => Ok(StemLevels::default()),
            Some(value) => StemLevels::parse(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn instrumental_reads_as_stems() {
        assert_eq!(BackingSource::parse("instrumental").unwrap(), BackingSource::Stems);
        assert_eq!(BackingSource::parse("original").unwrap(), BackingSource::Original);
        assert_eq!(BackingSource::parse("stems").unwrap(), BackingSource::Stems);
        assert_eq!(BackingSource::parse("vocals").unwrap_err().message, INVALID_BACKING_SOURCE_MESSAGE);
        assert!(BackingSource::parse_value(&json!(null)).is_err());
    }

    #[test]
    fn stems_are_named_as_the_stream_route_names_them() {
        assert_eq!(Stem::parse("vocals").unwrap(), Stem::Vocals);
        assert!(Stem::parse("drums").is_err());
    }

    #[test]
    fn stem_levels_are_held_from_zero_to_one() {
        assert_eq!(
            StemLevels::parse(&json!({ "guideVocal": 0, "instrumental": 1 })).unwrap(),
            StemLevels { guide_vocal: 0.0, instrumental: 1.0 }
        );
        assert_eq!(StemLevels::parse(&json!({ "guideVocal": 0.35, "instrumental": 0.8 })).unwrap().guide_vocal, 0.35);
        for bad in [
            json!({ "guideVocal": -0.01, "instrumental": 1 }),
            json!({ "guideVocal": 0, "instrumental": 1.01 }),
            json!({ "guideVocal": "0.5", "instrumental": 1 }),
            json!({ "instrumental": 1 }),
            json!(null),
        ] {
            assert_eq!(StemLevels::parse(&bad).unwrap_err().message, INVALID_STEM_LEVELS_MESSAGE, "{bad}");
        }
    }

    #[test]
    fn missing_stem_levels_mean_the_default() {
        assert_eq!(StemLevels::parse_optional(None).unwrap(), StemLevels::default());
        assert!(StemLevels::parse_optional(Some(&json!(null))).is_err());
    }
}
