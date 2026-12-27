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

/// One of a Track's audio files, named by what it is, not by whatever the
/// Track happens to be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackAudioFile {
    Original,
    Instrumental,
    Vocals,
}

impl TrackAudioFile {
    /// Where a Server serves it.
    pub fn path(self, track_id: &str) -> String {
        let query = match self {
            TrackAudioFile::Original => "source=original",
            TrackAudioFile::Instrumental => "stem=instrumental",
            TrackAudioFile::Vocals => "stem=vocals",
        };
        format!("/api/tracks/{track_id}/backing?{query}")
    }
}

/// What the engine plays: the Backing Source, and the Stem Levels it blends them at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackingSelection {
    pub source: BackingSource,
    pub stem_levels: StemLevels,
}

impl BackingSelection {
    /// The file fetched first: the original audio, or the Instrumental Stem.
    pub fn primary_file(self) -> TrackAudioFile {
        match self.source {
            BackingSource::Original => TrackAudioFile::Original,
            BackingSource::Stems => TrackAudioFile::Instrumental,
        }
    }

    /// Whether the Vocals Stem is needed: only once the Guide Vocal will be
    /// heard. On Original the levels are only remembered.
    pub fn needs_guide_vocal(self) -> bool {
        self.source == BackingSource::Stems && self.stem_levels.guide_vocal > 0.0
    }

    /// The gain on each layer, in the engine's layer order: Original alone at
    /// unity; Stems as the Instrumental, then the Guide Vocal.
    pub fn layer_gains(self) -> Vec<f64> {
        match self.source {
            BackingSource::Original => vec![1.0],
            BackingSource::Stems => vec![self.stem_levels.instrumental, self.stem_levels.guide_vocal],
        }
    }
}

/// Which stored files a Mix's Backing Track is made from, and how.
///
/// Original is the one file. Stems are blended before the one stretch, but
/// only when both levels are above zero: a single Stem needs no blend, only
/// its level, which the backing gain applies after the stretch and the
/// Effects. All three scale linearly, so where the level goes does not change
/// what is heard, and the default 0/100 stays exactly the render a Mix against
/// the Instrumental Stem always was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackingPlan {
    /// One file, heard at `level` on top of the backing gain.
    File { file: TrackAudioFile, level: f64 },
    /// Both Stems summed at their levels.
    Blend(StemLevels),
}

impl BackingPlan {
    pub fn new(source: BackingSource, levels: StemLevels) -> BackingPlan {
        match source {
            BackingSource::Original => BackingPlan::File { file: TrackAudioFile::Original, level: 1.0 },
            BackingSource::Stems if levels.guide_vocal == 0.0 => {
                BackingPlan::File { file: TrackAudioFile::Instrumental, level: levels.instrumental }
            }
            BackingSource::Stems if levels.instrumental == 0.0 => {
                BackingPlan::File { file: TrackAudioFile::Vocals, level: levels.guide_vocal }
            }
            BackingSource::Stems => BackingPlan::Blend(levels),
        }
    }

    /// What the backing gain is multiplied by.
    pub fn level(self) -> f64 {
        match self {
            BackingPlan::File { level, .. } => level,
            BackingPlan::Blend(_) => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_mix_blends_the_stems_only_when_both_are_heard() {
        let plan =
            |source, guide_vocal, instrumental| BackingPlan::new(source, StemLevels { guide_vocal, instrumental });
        assert_eq!(
            plan(BackingSource::Original, 0.5, 0.5),
            BackingPlan::File { file: TrackAudioFile::Original, level: 1.0 }
        );
        assert_eq!(
            plan(BackingSource::Stems, 0.0, 0.8),
            BackingPlan::File { file: TrackAudioFile::Instrumental, level: 0.8 }
        );
        assert_eq!(
            plan(BackingSource::Stems, 0.3, 0.0),
            BackingPlan::File { file: TrackAudioFile::Vocals, level: 0.3 }
        );
        let both = plan(BackingSource::Stems, 0.25, 0.5);
        assert_eq!(both, BackingPlan::Blend(StemLevels { guide_vocal: 0.25, instrumental: 0.5 }));
        assert_eq!(both.level(), 1.0);
        // Both silent: a silent backing of the Stems' own length, not a failure.
        assert_eq!(
            plan(BackingSource::Stems, 0.0, 0.0),
            BackingPlan::File { file: TrackAudioFile::Instrumental, level: 0.0 }
        );
    }

    fn selection(source: BackingSource, guide_vocal: f64, instrumental: f64) -> BackingSelection {
        BackingSelection { source, stem_levels: StemLevels { guide_vocal, instrumental } }
    }

    #[test]
    fn fetches_the_original_for_original_and_the_instrumental_first_for_stems() {
        assert_eq!(selection(BackingSource::Original, 0.0, 1.0).primary_file(), TrackAudioFile::Original);
        assert_eq!(selection(BackingSource::Stems, 0.0, 1.0).primary_file(), TrackAudioFile::Instrumental);
    }

    #[test]
    fn names_each_file_by_what_it_is() {
        assert_eq!(TrackAudioFile::Original.path("t1"), "/api/tracks/t1/backing?source=original");
        assert_eq!(TrackAudioFile::Instrumental.path("t1"), "/api/tracks/t1/backing?stem=instrumental");
        assert_eq!(TrackAudioFile::Vocals.path("t1"), "/api/tracks/t1/backing?stem=vocals");
    }

    #[test]
    fn fetches_the_vocals_stem_only_once_the_guide_vocal_will_be_heard() {
        assert!(!selection(BackingSource::Stems, 0.0, 1.0).needs_guide_vocal());
        assert!(!selection(BackingSource::Stems, 0.0, 0.0).needs_guide_vocal());
        assert!(selection(BackingSource::Stems, 0.01, 1.0).needs_guide_vocal());
        assert!(!selection(BackingSource::Original, 1.0, 1.0).needs_guide_vocal());
    }

    #[test]
    fn plays_original_as_the_one_layer_at_unity() {
        assert_eq!(selection(BackingSource::Original, 0.5, 0.2).layer_gains(), vec![1.0]);
    }

    #[test]
    fn gives_stems_the_instrumental_first_then_the_guide_vocal() {
        assert_eq!(selection(BackingSource::Stems, 0.3, 0.8).layer_gains(), vec![0.8, 0.3]);
    }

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
