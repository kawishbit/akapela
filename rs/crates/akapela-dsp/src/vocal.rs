//! A Take's dry vocal over the Backing Track. The Review screen's engines
//! and the Mix render both mix it in through `VocalLayer`, after the Backing
//! Track's Effects, so the two sides run on one clock.
//!
//! The vocal is placed against the Backing Track's song position: its first
//! sample plays when the song reaches `start + nudge`. Tempo is locked to
//! what the Take was sung at, so one second of vocal still covers `tempo`
//! seconds of song, and the dry vocal needs no stretching of its own.

use std::sync::Arc;

use crate::{Audio, Effects, EffectsChain, Impulse};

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

/// The vocal as one playback or render runs it. Never allocates once its
/// scratch buffer has grown to the largest block, so it can live on an
/// audio thread.
pub struct VocalLayer {
    vocal: Arc<PreparedVocal>,
    chain: EffectsChain,
    mix: VocalMix,
    /// The vocal must be placed against the song before the next block:
    /// at the start, and whenever the nudge changes.
    unplaced: bool,
    /// The vocal frame the next output frame plays; negative is silence first.
    cursor: i64,
    scratch: Vec<f32>,
}

impl VocalLayer {
    /// The impulse must be prepared for the vocal's rate.
    pub fn new(vocal: Arc<PreparedVocal>, impulse: Arc<Impulse>) -> VocalLayer {
        VocalLayer {
            vocal,
            chain: EffectsChain::new(impulse, 2),
            mix: VocalMix::default(),
            unplaced: true,
            cursor: 0,
            scratch: Vec::with_capacity(4096 * 2),
        }
    }

    pub fn vocal_mix(&self) -> VocalMix {
        self.mix
    }

    /// Heard from the next block. A new nudge moves the vocal; anything
    /// else leaves it where it is.
    pub fn set(&mut self, mix: VocalMix) {
        if mix.nudge_ms != self.mix.nudge_ms {
            self.unplaced = true;
        }
        self.mix = mix;
        self.chain.set(mix.effects);
    }

    /// Where the vocal stands when the song is at `song_seconds`.
    fn place(&mut self, song_seconds: f64) {
        let vocal = &self.vocal;
        let since_start = song_seconds - vocal.start_seconds - self.mix.nudge_ms as f64 / 1000.0;
        self.cursor = (since_start / vocal.tempo * vocal.rate as f64).round() as i64;
        self.unplaced = false;
    }

    /// Mixes the vocal into a block of the Backing Track, interleaved stereo,
    /// that starts at song position `song_seconds`. The Backing Track gets
    /// its gain here too.
    pub fn mix(&mut self, block: &mut [f32], song_seconds: f64) {
        if self.unplaced {
            self.place(song_seconds);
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
    fn layer(frames: usize, start_seconds: f64, tempo: f64, mix: VocalMix) -> VocalLayer {
        let vocal =
            Vocal { audio: Audio { samples: vec![1.0; frames], sample_rate: RATE, channels: 1 }, start_seconds, tempo };
        let impulse = Impulse::new(Audio { samples: vec![1.0], sample_rate: RATE, channels: 1 }, RATE).unwrap();
        let mut layer = VocalLayer::new(PreparedVocal::new(vocal, RATE).unwrap(), impulse);
        layer.set(mix);
        layer
    }

    /// The left channel of a silent Backing Track block with the vocal mixed in.
    fn heard(layer: &mut VocalLayer, frames: usize, song_seconds: f64) -> Vec<f32> {
        let mut block = vec![0.0; frames * 2];
        layer.mix(&mut block, song_seconds);
        block.chunks(2).map(|frame| frame[0]).collect()
    }

    #[test]
    fn the_vocal_starts_where_the_take_began_in_the_song() {
        let mut layer = layer(4, 1.0, 1.0, VocalMix::default());
        // The block starts 3 ms before the Take did.
        assert_eq!(heard(&mut layer, 8, 0.997), [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn a_block_from_inside_the_take_plays_on_from_there() {
        let mut layer = layer(4, 1.0, 1.0, VocalMix::default());
        assert_eq!(heard(&mut layer, 4, 1.002), [1.0, 1.0, 0.0, 0.0]);
        assert_eq!(heard(&mut layer, 2, 1.006), [0.0, 0.0]);
    }

    #[test]
    fn a_positive_nudge_plays_the_vocal_later() {
        let mut later = layer(2, 1.0, 1.0, VocalMix { nudge_ms: 2, ..VocalMix::default() });
        assert_eq!(heard(&mut later, 5, 1.0), [0.0, 0.0, 1.0, 1.0, 0.0]);
        let mut earlier = layer(4, 1.0, 1.0, VocalMix { nudge_ms: -2, ..VocalMix::default() });
        assert_eq!(heard(&mut earlier, 3, 1.0), [1.0, 1.0, 0.0]);
    }

    #[test]
    fn at_a_slower_tempo_the_song_takes_longer_to_reach_the_take() {
        // Sung at half tempo: 2 ms of song is 4 ms of listening.
        let mut layer = layer(1, 1.0, 0.5, VocalMix::default());
        assert_eq!(heard(&mut layer, 6, 0.998), [0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_new_nudge_moves_the_vocal_and_a_new_gain_does_not() {
        let mut layer = layer(10, 0.0, 1.0, VocalMix::default());
        assert_eq!(heard(&mut layer, 2, 0.0), [1.0, 1.0]);
        layer.set(VocalMix { vocal_gain: 0.5, ..VocalMix::default() });
        assert_eq!(heard(&mut layer, 2, 0.002), [0.5, 0.5]);
        layer.set(VocalMix { vocal_gain: 0.5, nudge_ms: 3, ..VocalMix::default() });
        // Song at 4 ms: the vocal is now placed 1 ms into itself.
        assert_eq!(heard(&mut layer, 1, 0.004), [0.5]);
        assert_eq!(layer.cursor, 2);
    }

    #[test]
    fn the_backing_gain_scales_the_backing_track_only() {
        let mix = VocalMix { backing_gain: 0.25, vocal_gain: 2.0, ..VocalMix::default() };
        let mut block = vec![0.8, 0.4];
        layer(1, 10.0, 1.0, mix).mix(&mut block, 0.0);
        assert_eq!(block, [0.2, 0.1]);
        let mut both = vec![0.8, 0.4];
        layer(1, 10.0, 1.0, mix).mix(&mut both, 10.0);
        assert_eq!(both, [2.2, 2.1]);
    }
}
