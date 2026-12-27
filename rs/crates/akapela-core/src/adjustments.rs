//! Adjustments: the playback settings applied to a Backing Track, never to
//! what the singer sang. The live engine and the Mix render read the same shape
//! and the same arithmetic, which lives here.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::parse::{boolean, int_between, object};
use crate::{Error, Result};

/// Which side of a Mix the Effects colour. One target governs reverb and
/// low-pass together, because they are one set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EffectsTarget {
    Vocal,
    /// What the Effects always coloured before there was a choice, so a stored
    /// row that predates the field keeps meaning what it meant.
    #[default]
    Backing,
    Both,
    None,
}

impl EffectsTarget {
    pub const ALL: [EffectsTarget; 4] =
        [EffectsTarget::Vocal, EffectsTarget::Backing, EffectsTarget::Both, EffectsTarget::None];

    pub fn reaches_vocal(self) -> bool {
        matches!(self, EffectsTarget::Vocal | EffectsTarget::Both)
    }

    pub fn reaches_backing(self) -> bool {
        matches!(self, EffectsTarget::Backing | EffectsTarget::Both)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            EffectsTarget::Vocal => "vocal",
            EffectsTarget::Backing => "backing",
            EffectsTarget::Both => "both",
            EffectsTarget::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<EffectsTarget> {
        EffectsTarget::ALL.into_iter().find(|target| target.as_str() == text)
    }
}

pub const PITCH_SEMITONES_MIN: i64 = -12;
pub const PITCH_SEMITONES_MAX: i64 = 12;
pub const TEMPO_PERCENT_MIN: i64 = 50;
pub const TEMPO_PERCENT_MAX: i64 = 150;
pub const REVERB_AMOUNT_MIN: i64 = 0;
pub const REVERB_AMOUNT_MAX: i64 = 100;
pub const LOWPASS_HZ_MIN: i64 = 200;
pub const LOWPASS_HZ_MAX: i64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Adjustments {
    /// Whole semitones, negative to lower the key. Ignored when `linked`.
    pub pitch_semitones: i32,
    /// Playback speed as a percentage of the original; 100 is unchanged.
    pub tempo_percent: i32,
    /// When true pitch follows tempo like a turntable.
    pub linked: bool,
    /// Dry/wet toward a reverberant signal, 0 to 100; 0 bypasses it.
    pub reverb_amount: i32,
    /// Low-pass cutoff in Hz, 200 to 20000; 20000 bypasses it.
    pub lowpass_hz: i32,
    #[serde(default)]
    pub effects_target: EffectsTarget,
}

impl Default for Adjustments {
    fn default() -> Self {
        Adjustments {
            pitch_semitones: 0,
            tempo_percent: 100,
            linked: false,
            reverb_amount: 0,
            lowpass_hz: 20_000,
            effects_target: EffectsTarget::Backing,
        }
    }
}

pub const INVALID_ADJUSTMENTS_MESSAGE: &str = "Adjustments need a whole-number pitch from -12 to 12 semitones, \
a whole-number tempo from 50 to 150 percent, a linked flag, a whole-number reverb amount from 0 to 100, \
a whole-number low-pass cutoff from 200 to 20000 Hz, and an Effects Target of vocal, backing, both, none.";

impl Adjustments {
    /// Turns untrusted input into Adjustments. `reverbAmount`, `lowpassHz` and
    /// `effectsTarget` default when absent, so every row written before each of
    /// them existed still parses; that tolerance is the whole migration.
    pub fn parse(input: &Value) -> Result<Adjustments> {
        Adjustments::parse_inner(input).ok_or_else(|| Error::invalid(INVALID_ADJUSTMENTS_MESSAGE))
    }

    fn parse_inner(input: &Value) -> Option<Adjustments> {
        let map = object(input)?;
        let defaults = Adjustments::default();
        let reverb = match map.get("reverbAmount") {
            None => defaults.reverb_amount as i64,
            value => int_between(value, REVERB_AMOUNT_MIN, REVERB_AMOUNT_MAX)?,
        };
        let lowpass = match map.get("lowpassHz") {
            None => defaults.lowpass_hz as i64,
            value => int_between(value, LOWPASS_HZ_MIN, LOWPASS_HZ_MAX)?,
        };
        let target = match map.get("effectsTarget") {
            None => defaults.effects_target,
            Some(value) => EffectsTarget::parse(value.as_str()?)?,
        };
        Some(Adjustments {
            pitch_semitones: int_between(map.get("pitchSemitones"), PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX)? as i32,
            tempo_percent: int_between(map.get("tempoPercent"), TEMPO_PERCENT_MIN, TEMPO_PERCENT_MAX)? as i32,
            linked: boolean(map.get("linked"))?,
            reverb_amount: reverb as i32,
            lowpass_hz: lowpass as i32,
            effects_target: target,
        })
    }

    /// The stretch's time ratio: output length over input length, so a slower
    /// tempo is a ratio above one.
    pub fn time_ratio(&self) -> f64 {
        100.0 / self.tempo_percent as f64
    }

    /// The playback rate the stretch is asked for: 1.0 unchanged, 0.8 slower.
    pub fn tempo_rate(&self) -> f64 {
        self.tempo_percent as f64 / 100.0
    }

    /// The pitch as a frequency multiplier: the equal-tempered semitone, or the
    /// tempo itself when linked, the way a record sped up rises in pitch.
    pub fn pitch_scale(&self) -> f64 {
        if self.linked { self.tempo_rate() } else { 2f64.powf(self.pitch_semitones as f64 / 12.0) }
    }

    /// The pitch shift actually heard, in semitones; fractional when linked.
    pub fn effective_pitch_semitones(&self) -> f64 {
        if self.linked { 12.0 * self.tempo_rate().log2() } else { self.pitch_semitones as f64 }
    }

    /// What the stretcher is asked for to play these Adjustments.
    pub fn stretch(&self) -> akapela_dsp::Stretch {
        akapela_dsp::Stretch { semitones: self.effective_pitch_semitones(), tempo: self.tempo_rate() }
    }

    /// The Effects as set, whichever signal they reach.
    pub fn effects(&self) -> akapela_dsp::Effects {
        akapela_dsp::Effects { reverb_amount: self.reverb_amount, lowpass_hz: self.lowpass_hz }
    }

    /// The Effects the Backing Track gets: none unless the Effects Target reaches it.
    pub fn backing_effects(&self) -> akapela_dsp::Effects {
        if self.effects_target.reaches_backing() { self.effects() } else { akapela_dsp::Effects::NEUTRAL }
    }

    /// The Effects a Take's dry vocal gets: none unless the Effects Target reaches it.
    pub fn vocal_effects(&self) -> akapela_dsp::Effects {
        if self.effects_target.reaches_vocal() { self.effects() } else { akapela_dsp::Effects::NEUTRAL }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid() -> Value {
        json!({ "pitchSemitones": -3, "tempoPercent": 85, "linked": false, "reverbAmount": 40, "lowpassHz": 8000, "effectsTarget": "both" })
    }

    #[test]
    fn the_effects_reach_only_what_the_effects_target_aims_at() {
        let set = Adjustments { reverb_amount: 30, lowpass_hz: 4000, ..Adjustments::default() };
        let on = akapela_dsp::Effects { reverb_amount: 30, lowpass_hz: 4000 };
        let off = akapela_dsp::Effects::NEUTRAL;
        for (target, backing, vocal) in [
            (EffectsTarget::Backing, on, off),
            (EffectsTarget::Vocal, off, on),
            (EffectsTarget::Both, on, on),
            (EffectsTarget::None, off, off),
        ] {
            let adjustments = Adjustments { effects_target: target, ..set };
            assert_eq!((adjustments.backing_effects(), adjustments.vocal_effects()), (backing, vocal), "{target:?}");
        }
    }

    #[test]
    fn parses_valid_adjustments() {
        assert_eq!(
            Adjustments::parse(&valid()).unwrap(),
            Adjustments {
                pitch_semitones: -3,
                tempo_percent: 85,
                linked: false,
                reverb_amount: 40,
                lowpass_hz: 8000,
                effects_target: EffectsTarget::Both
            }
        );
    }

    #[test]
    fn rows_from_before_the_effects_still_parse_at_their_bypassed_values() {
        let parsed = Adjustments::parse(&json!({ "pitchSemitones": 2, "tempoPercent": 100, "linked": true })).unwrap();
        assert_eq!(
            (parsed.reverb_amount, parsed.lowpass_hz, parsed.effects_target),
            (0, 20_000, EffectsTarget::Backing)
        );
    }

    #[test]
    fn refuses_anything_out_of_range_or_of_the_wrong_kind() {
        let cases = [
            ("pitchSemitones", json!(13)),
            ("pitchSemitones", json!(-13)),
            ("pitchSemitones", json!(1.5)),
            ("tempoPercent", json!(49)),
            ("tempoPercent", json!(151)),
            ("tempoPercent", json!("100")),
            ("linked", json!(1)),
            ("reverbAmount", json!(101)),
            ("reverbAmount", json!(null)),
            ("lowpassHz", json!(199)),
            ("lowpassHz", json!(20_001)),
            ("effectsTarget", json!("left")),
        ];
        for (field, value) in cases {
            let mut input = valid();
            input[field] = value.clone();
            let error = Adjustments::parse(&input).expect_err(&format!("{field} = {value}"));
            assert_eq!(error.message, INVALID_ADJUSTMENTS_MESSAGE);
        }
        assert!(Adjustments::parse(&json!(null)).is_err());
        assert!(Adjustments::parse(&json!("x")).is_err());
    }

    #[test]
    fn whole_numbers_written_with_a_fraction_are_whole() {
        let mut input = valid();
        input["tempoPercent"] = json!(90.0);
        assert_eq!(Adjustments::parse(&input).unwrap().tempo_percent, 90);
    }

    #[test]
    fn pitch_follows_tempo_when_linked() {
        let linked = Adjustments { linked: true, tempo_percent: 125, pitch_semitones: 5, ..Adjustments::default() };
        assert_eq!(linked.pitch_scale(), 1.25);
        assert!((linked.effective_pitch_semitones() - 12.0 * 1.25f64.log2()).abs() < 1e-12);
        let free = Adjustments { pitch_semitones: 12, tempo_percent: 50, ..Adjustments::default() };
        assert_eq!(free.pitch_scale(), 2.0);
        assert_eq!(free.time_ratio(), 2.0);
        assert_eq!(free.effective_pitch_semitones(), 12.0);
    }

    #[test]
    fn the_effects_target_says_which_side_it_reaches() {
        assert!(EffectsTarget::Vocal.reaches_vocal() && !EffectsTarget::Vocal.reaches_backing());
        assert!(EffectsTarget::Both.reaches_vocal() && EffectsTarget::Both.reaches_backing());
        assert!(!EffectsTarget::None.reaches_vocal() && !EffectsTarget::None.reaches_backing());
    }

    #[test]
    fn serializes_with_the_wire_names() {
        assert_eq!(serde_json::to_value(Adjustments::parse(&valid()).unwrap()).unwrap(), valid());
    }
}
