//! A Take's dry vocal over the Backing Track, for the Review screen. Both
//! engines mix it into the Backing Track after its Effects, so the two
//! sides run on one clock.
//!
//! The vocal is placed against the Backing Track's song position: its first
//! sample plays when the song reaches `start + nudge`. Tempo is locked to
//! what the Take was sung at, so one second of vocal still covers `tempo`
//! seconds of song, and the dry vocal needs no stretching of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use akapela_dsp::{Audio, Effects, EffectsChain, Impulse};

/// A Take to play over the Backing Track.
#[derive(Clone, Debug)]
pub struct Vocal {
    /// The dry vocal, at any rate and layout.
    pub audio: Audio,
    /// The song position the Take began at, in seconds.
    pub start_seconds: f64,
    /// The tempo rate it was sung at: song seconds per second.
    pub tempo: f64,
}

/// How the vocal is balanced against the Backing Track, heard within a block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VocalMix {
    /// Moves the vocal later (positive) or earlier against the song, in ms.
    pub nudge_ms: i64,
    pub vocal_gain: f32,
    pub backing_gain: f32,
    /// The reverb and low-pass the Effects Target gives the vocal.
    pub effects: Effects,
}

impl Default for VocalMix {
    fn default() -> Self {
        VocalMix { nudge_ms: 0, vocal_gain: 1.0, backing_gain: 1.0, effects: Effects::NEUTRAL }
    }
}

/// A vocal ready for one output: mono, at the output's rate. Preparing
/// resamples, so it is done before handing it to an engine.
pub struct PreparedVocal {
    samples: Vec<f32>,
    rate: u32,
    start_seconds: f64,
    tempo: f64,
}

impl PreparedVocal {
    /// Folds the vocal to mono and resamples it for an output at `rate`.
    pub fn new(vocal: Vocal, rate: u32) -> Result<Arc<PreparedVocal>, String> {
        let Vocal { audio, start_seconds, tempo } = vocal;
        let channels = audio.channels.max(1);
        let mono = Audio {
            samples: audio.samples.chunks(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect(),
            sample_rate: audio.sample_rate,
            channels: 1,
        };
        let samples = mono.resampled(rate)?.samples;
        Ok(Arc::new(PreparedVocal { samples, rate, start_seconds, tempo: if tempo > 0.0 { tempo } else { 1.0 } }))
    }
}

/// The live `VocalMix`, shared with the audio thread: atomics only.
#[derive(Default)]
pub(crate) struct Controls {
    nudge_ms: AtomicU64,
    vocal_gain: AtomicU32,
    backing_gain: AtomicU32,
    /// Reverb amount (high half) and low-pass Hz (low half).
    effects: AtomicU64,
    /// Bumped on every change.
    version: AtomicU64,
}

impl Controls {
    pub(crate) fn new() -> Controls {
        let controls = Controls::default();
        controls.set(VocalMix::default());
        controls
    }

    pub(crate) fn set(&self, mix: VocalMix) {
        self.nudge_ms.store(mix.nudge_ms as u64, Ordering::Relaxed);
        self.vocal_gain.store(mix.vocal_gain.max(0.0).to_bits(), Ordering::Relaxed);
        self.backing_gain.store(mix.backing_gain.max(0.0).to_bits(), Ordering::Relaxed);
        self.effects.store(pack(mix.effects), Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }

    fn get(&self) -> VocalMix {
        VocalMix {
            nudge_ms: self.nudge_ms.load(Ordering::Relaxed) as i64,
            vocal_gain: f32::from_bits(self.vocal_gain.load(Ordering::Relaxed)),
            backing_gain: f32::from_bits(self.backing_gain.load(Ordering::Relaxed)),
            effects: unpack(self.effects.load(Ordering::Relaxed)),
        }
    }
}

pub(crate) fn pack(effects: Effects) -> u64 {
    ((effects.reverb_amount as u32 as u64) << 32) | effects.lowpass_hz as u32 as u64
}

pub(crate) fn unpack(bits: u64) -> Effects {
    Effects { reverb_amount: (bits >> 32) as u32 as i32, lowpass_hz: bits as u32 as i32 }
}

/// The vocal as one playback runs it. Lives on the audio thread; never
/// allocates once its scratch buffer has grown to the largest block.
pub(crate) struct Voice {
    vocal: Arc<PreparedVocal>,
    controls: Arc<Controls>,
    chain: EffectsChain,
    mix: VocalMix,
    /// The version of `controls` last read; `None` before the first block.
    seen: Option<u64>,
    /// The vocal frame the next output frame plays; negative is silence first.
    cursor: i64,
    scratch: Vec<f32>,
}

impl Voice {
    pub(crate) fn new(vocal: Arc<PreparedVocal>, controls: Arc<Controls>, impulse: Arc<Impulse>) -> Voice {
        Voice {
            vocal,
            controls,
            chain: EffectsChain::new(impulse, 2),
            mix: VocalMix::default(),
            seen: None,
            cursor: 0,
            scratch: Vec::with_capacity(4096 * 2),
        }
    }

    /// Where the vocal stands when the song is at `song_seconds`.
    fn place(&mut self, song_seconds: f64) {
        let vocal = &self.vocal;
        let since_start = song_seconds - vocal.start_seconds - self.mix.nudge_ms as f64 / 1000.0;
        self.cursor = (since_start / vocal.tempo * vocal.rate as f64).round() as i64;
    }

    /// Mixes the vocal into a block of the Backing Track, interleaved stereo,
    /// that starts at song position `song_seconds`. The Backing Track gets
    /// its gain here too.
    pub(crate) fn mix(&mut self, block: &mut [f32], song_seconds: f64) {
        let version = self.controls.version.load(Ordering::Acquire);
        if self.seen != Some(version) {
            let mix = self.controls.get();
            let nudged = self.seen.is_none() || mix.nudge_ms != self.mix.nudge_ms;
            self.mix = mix;
            self.chain.set(mix.effects);
            self.seen = Some(version);
            if nudged {
                self.place(song_seconds);
            }
        }
        let frames = block.len() / 2;
        self.scratch.resize(frames * 2, 0.0);
        let samples = &self.vocal.samples;
        for (i, frame) in self.scratch.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let at = self.cursor + i as i64;
            let sample = if at >= 0 { samples.get(at as usize).copied().unwrap_or(0.0) } else { 0.0 };
            frame[0] = sample;
            frame[1] = sample;
        }
        self.cursor += frames as i64;
        self.chain.process(&mut self.scratch);
        let (vocal_gain, backing_gain) = (self.mix.vocal_gain, self.mix.backing_gain);
        for (out, vocal) in block.iter_mut().zip(&self.scratch) {
            *out = *out * backing_gain + vocal * vocal_gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1_000;

    /// A vocal of `frames` ones, so where it lands is plain to see.
    fn voice(frames: usize, start_seconds: f64, tempo: f64, mix: VocalMix) -> Voice {
        let vocal =
            Vocal { audio: Audio { samples: vec![1.0; frames], sample_rate: RATE, channels: 1 }, start_seconds, tempo };
        let controls = Arc::new(Controls::new());
        controls.set(mix);
        let impulse = Impulse::new(Audio { samples: vec![1.0], sample_rate: RATE, channels: 1 }, RATE).unwrap();
        Voice::new(PreparedVocal::new(vocal, RATE).unwrap(), controls, impulse)
    }

    /// The left channel of a silent Backing Track block with the vocal mixed in.
    fn heard(voice: &mut Voice, frames: usize, song_seconds: f64) -> Vec<f32> {
        let mut block = vec![0.0; frames * 2];
        voice.mix(&mut block, song_seconds);
        block.chunks(2).map(|frame| frame[0]).collect()
    }

    #[test]
    fn the_vocal_starts_where_the_take_began_in_the_song() {
        let mut voice = voice(4, 1.0, 1.0, VocalMix::default());
        // The block starts 3 ms before the Take did.
        assert_eq!(heard(&mut voice, 8, 0.997), [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn a_block_from_inside_the_take_plays_on_from_there() {
        let mut voice = voice(4, 1.0, 1.0, VocalMix::default());
        assert_eq!(heard(&mut voice, 4, 1.002), [1.0, 1.0, 0.0, 0.0]);
        assert_eq!(heard(&mut voice, 2, 1.006), [0.0, 0.0]);
    }

    #[test]
    fn a_positive_nudge_plays_the_vocal_later() {
        let mut later = voice(2, 1.0, 1.0, VocalMix { nudge_ms: 2, ..VocalMix::default() });
        assert_eq!(heard(&mut later, 5, 1.0), [0.0, 0.0, 1.0, 1.0, 0.0]);
        let mut earlier = voice(4, 1.0, 1.0, VocalMix { nudge_ms: -2, ..VocalMix::default() });
        assert_eq!(heard(&mut earlier, 3, 1.0), [1.0, 1.0, 0.0]);
    }

    #[test]
    fn at_a_slower_tempo_the_song_takes_longer_to_reach_the_take() {
        // Sung at half tempo: 2 ms of song is 4 ms of listening.
        let mut voice = voice(1, 1.0, 0.5, VocalMix::default());
        assert_eq!(heard(&mut voice, 6, 0.998), [0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_new_nudge_moves_the_vocal_and_a_new_gain_does_not() {
        let controls;
        let mut voice = {
            let v = voice(10, 0.0, 1.0, VocalMix::default());
            controls = v.controls.clone();
            v
        };
        assert_eq!(heard(&mut voice, 2, 0.0), [1.0, 1.0]);
        controls.set(VocalMix { vocal_gain: 0.5, ..VocalMix::default() });
        assert_eq!(heard(&mut voice, 2, 0.002), [0.5, 0.5]);
        controls.set(VocalMix { vocal_gain: 0.5, nudge_ms: 3, ..VocalMix::default() });
        // Song at 4 ms: the vocal is now placed 1 ms into itself.
        assert_eq!(heard(&mut voice, 1, 0.004), [0.5]);
        assert_eq!(voice.cursor, 2);
    }

    #[test]
    fn the_backing_gain_scales_the_backing_track_only() {
        let mix = VocalMix { backing_gain: 0.25, vocal_gain: 2.0, ..VocalMix::default() };
        let mut block = vec![0.8, 0.4];
        voice(1, 10.0, 1.0, mix).mix(&mut block, 0.0);
        assert_eq!(block, [0.2, 0.1]);
        let mut both = vec![0.8, 0.4];
        voice(1, 10.0, 1.0, mix).mix(&mut both, 10.0);
        assert_eq!(both, [2.2, 2.1]);
    }

    #[test]
    fn effects_pack_and_unpack() {
        let effects = Effects { reverb_amount: 35, lowpass_hz: 4_200 };
        assert_eq!(unpack(pack(effects)), effects);
    }
}
