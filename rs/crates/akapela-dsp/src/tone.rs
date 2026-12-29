//! Tone: a high-pass, then a three-band EQ. Part of a Memo's Memo Sound,
//! before the reverb and low-pass the Effects chain already has.
//!
//! Like the Effects chain it is a per-sample state machine, so a render is
//! sample-identical to what was heard live with the same settings, and each
//! filter is out of the path at its neutral value.

use crate::effects::{Biquad, BiquadState};

/// The high-pass cutoff that bypasses it: the bottom of its range.
pub const HIGHPASS_OFF_HZ: i32 = 20;
/// Where the EQ's three bands sit: a low shelf, a bell, and a high shelf.
pub const LOW_SHELF_HZ: f64 = 200.0;
pub const MID_HZ: f64 = 1_000.0;
pub const HIGH_SHELF_HZ: f64 = 4_000.0;
const MID_Q: f64 = 0.9;

/// What the Tone stage is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    /// High-pass cutoff in Hz, 20 to 400; 20 bypasses it.
    pub highpass_hz: i32,
    /// Each band's gain in dB, −12 to 12; 0 bypasses it.
    pub low_db: i32,
    pub mid_db: i32,
    pub high_db: i32,
}

impl Default for Tone {
    fn default() -> Self {
        Tone::NEUTRAL
    }
}

impl Tone {
    pub const NEUTRAL: Tone = Tone { highpass_hz: HIGHPASS_OFF_HZ, low_db: 0, mid_db: 0, high_db: 0 };

    pub fn is_neutral(self) -> bool {
        self == Tone::NEUTRAL
    }

    /// Packed into one word, for an engine that hands it across threads atomically.
    pub fn pack(self) -> u64 {
        let byte = |db: i32| (db.clamp(-128, 127) as i8 as u8) as u64;
        ((self.highpass_hz.clamp(0, u16::MAX as i32) as u64) << 24)
            | (byte(self.low_db) << 16)
            | (byte(self.mid_db) << 8)
            | byte(self.high_db)
    }

    pub fn unpack(bits: u64) -> Tone {
        let db = |shift: u32| ((bits >> shift) as u8 as i8) as i32;
        Tone { highpass_hz: ((bits >> 24) & 0xffff) as i32, low_db: db(16), mid_db: db(8), high_db: db(0) }
    }

    /// The filters in force, in the order they run.
    fn filters(self, sample_rate: u32) -> Vec<Biquad> {
        let mut filters = Vec::new();
        if self.highpass_hz > HIGHPASS_OFF_HZ {
            filters.push(Biquad::highpass(self.highpass_hz as f64, sample_rate));
        }
        if self.low_db != 0 {
            filters.push(Biquad::shelf(false, LOW_SHELF_HZ, self.low_db as f64, sample_rate));
        }
        if self.mid_db != 0 {
            filters.push(Biquad::peaking(MID_HZ, MID_Q, self.mid_db as f64, sample_rate));
        }
        if self.high_db != 0 {
            filters.push(Biquad::shelf(true, HIGH_SHELF_HZ, self.high_db as f64, sample_rate));
        }
        filters
    }
}

/// The Tone over interleaved audio. A filter keeps its memory while only
/// its setting changes, so moving a slider never clicks; one that leaves the
/// path starts from silence when it comes back.
pub struct ToneChain {
    sample_rate: u32,
    channels: usize,
    tone: Tone,
    /// Each filter in force, keyed by what it is, with one memory per channel.
    stages: Vec<(Stage, Biquad, Vec<BiquadState>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Highpass,
    Low,
    Mid,
    High,
}

impl ToneChain {
    pub fn new(sample_rate: u32, channels: usize) -> ToneChain {
        ToneChain { sample_rate, channels: channels.max(1), tone: Tone::NEUTRAL, stages: Vec::new() }
    }

    pub fn tone(&self) -> Tone {
        self.tone
    }

    /// Takes effect from the next sample.
    pub fn set(&mut self, tone: Tone) {
        if tone == self.tone {
            return;
        }
        let wanted = [
            (Stage::Highpass, tone.highpass_hz > HIGHPASS_OFF_HZ),
            (Stage::Low, tone.low_db != 0),
            (Stage::Mid, tone.mid_db != 0),
            (Stage::High, tone.high_db != 0),
        ];
        let mut filters = tone.filters(self.sample_rate).into_iter();
        let mut stages = Vec::new();
        for (stage, on) in wanted {
            if !on {
                continue;
            }
            let filter = filters.next().expect("one filter per stage in force");
            let memory = self
                .stages
                .iter()
                .find(|(kept, ..)| *kept == stage)
                .map(|(_, _, memory)| memory.clone())
                .unwrap_or_else(|| vec![BiquadState::default(); self.channels]);
            stages.push((stage, filter, memory));
        }
        self.stages = stages;
        self.tone = tone;
    }

    /// Runs the stage in place over interleaved samples.
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.stages.is_empty() {
            return;
        }
        for frame in samples.chunks_mut(self.channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                for (_, filter, memory) in self.stages.iter_mut() {
                    *sample = memory[channel].process(filter, *sample);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / rate as f64).sin() as f32 * 0.5)
            .collect()
    }

    /// The RMS of the second half, once the filters have settled.
    fn level(samples: &[f32]) -> f64 {
        let tail = &samples[samples.len() / 2..];
        (tail.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt()
    }

    fn through(tone: Tone, input: &[f32], rate: u32) -> Vec<f32> {
        let mut chain = ToneChain::new(rate, 1);
        chain.set(tone);
        let mut out = input.to_vec();
        chain.process(&mut out);
        out
    }

    fn db(after: f64, before: f64) -> f64 {
        20.0 * (after / before).log10()
    }

    #[test]
    fn neutral_leaves_every_sample_alone() {
        let input = sine(440.0, 48_000, 0.1);
        assert_eq!(through(Tone::NEUTRAL, &input, 48_000), input);
    }

    #[test]
    fn the_high_pass_takes_out_the_rumble_and_keeps_the_voice() {
        let rate = 48_000;
        let tone = Tone { highpass_hz: 300, ..Tone::NEUTRAL };
        let low = sine(50.0, rate, 1.0);
        let voice = sine(2_000.0, rate, 1.0);
        assert!(db(level(&through(tone, &low, rate)), level(&low)) < -20.0);
        assert!(db(level(&through(tone, &voice, rate)), level(&voice)).abs() < 0.5);
    }

    #[test]
    fn each_band_lifts_or_cuts_its_own_part_of_the_spectrum() {
        let rate = 48_000;
        let cases = [
            (Tone { low_db: 12, ..Tone::NEUTRAL }, 40.0, 12.0),
            (Tone { low_db: -12, ..Tone::NEUTRAL }, 40.0, -12.0),
            (Tone { mid_db: 6, ..Tone::NEUTRAL }, MID_HZ, 6.0),
            (Tone { high_db: -12, ..Tone::NEUTRAL }, 16_000.0, -12.0),
        ];
        for (tone, hz, expected) in cases {
            let input = sine(hz, rate, 1.0);
            let change = db(level(&through(tone, &input, rate)), level(&input));
            assert!((change - expected).abs() < 1.0, "{tone:?} at {hz} Hz moved {change:.2} dB");
        }
        // A band leaves the others' frequencies close to alone.
        let input = sine(MID_HZ, rate, 1.0);
        let change =
            db(level(&through(Tone { low_db: 12, high_db: 12, ..Tone::NEUTRAL }, &input, rate)), level(&input));
        assert!(change.abs() < 3.0, "the shelves moved 1 kHz by {change:.2} dB");
    }

    #[test]
    fn a_render_cut_into_blocks_matches_one_in_a_single_pass() {
        let rate = 48_000;
        let tone = Tone { highpass_hz: 120, low_db: 3, mid_db: -4, high_db: 5 };
        let input: Vec<f32> = sine(330.0, rate, 0.3).iter().zip(sine(5_000.0, rate, 0.3)).map(|(a, b)| a + b).collect();
        let whole = through(tone, &input, rate);
        let mut chain = ToneChain::new(rate, 1);
        chain.set(tone);
        let mut blocks = input.clone();
        for block in blocks.chunks_mut(97) {
            chain.process(block);
        }
        assert_eq!(blocks, whole);
    }

    #[test]
    fn moving_a_slider_keeps_the_filters_memory() {
        let mut chain = ToneChain::new(48_000, 2);
        chain.set(Tone { low_db: 6, ..Tone::NEUTRAL });
        let mut block = vec![0.5; 64];
        chain.process(&mut block);
        let before = chain.stages[0].2[0];
        chain.set(Tone { low_db: 7, high_db: 2, ..Tone::NEUTRAL });
        assert_eq!(chain.stages.len(), 2);
        let after = chain.stages[0].2[0];
        assert_eq!((before.z1, before.z2), (after.z1, after.z2));
    }

    #[test]
    fn a_tone_survives_being_packed() {
        for tone in [Tone::NEUTRAL, Tone { highpass_hz: 400, low_db: -12, mid_db: 12, high_db: -1 }] {
            assert_eq!(Tone::unpack(tone.pack()), tone);
        }
    }
}
