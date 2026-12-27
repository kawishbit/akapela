//! What is heard, one block at a time: the Backing Track through the
//! stretch, then its Effects, then a Take's vocal over it with both gains.
//!
//! Every engine plays through `Mixer::next` (the native feeder thread, the
//! browser's AudioWorklet) and the Mix render calls the same function over
//! the whole song, so a Mix sounds like what the Review screen played.

use std::sync::Arc;

use crate::{
    Audio, Effects, EffectsChain, Impulse, PreparedVocal, Stretch, StretchError, Stretcher, Vocal, VocalLayer, VocalMix,
};

/// Frames per block, the size the native feeder pulls.
pub const BLOCK_FRAMES: usize = 512;

/// The stretch, the Backing Track's Effects, and the vocal, in the order they are heard.
pub struct Mixer {
    stretcher: Stretcher,
    effects: EffectsChain,
    vocal: Option<VocalLayer>,
    /// Where a Backing Track that is not stereo is pulled before it is made stereo.
    scratch: Vec<f32>,
}

impl Mixer {
    /// `effects` must be stereo, at the stretcher's output rate.
    pub fn new(stretcher: Stretcher, effects: EffectsChain, vocal: Option<VocalLayer>) -> Mixer {
        let scratch = Vec::with_capacity(4096 * stretcher.channels().max(1));
        Mixer { stretcher, effects, vocal, scratch }
    }

    pub fn stretcher(&mut self) -> &mut Stretcher {
        &mut self.stretcher
    }

    pub fn effects(&mut self) -> &mut EffectsChain {
        &mut self.effects
    }

    pub fn vocal(&mut self) -> Option<&mut VocalLayer> {
        self.vocal.as_mut()
    }

    /// Source position of the audio most recently handed out, in seconds of song.
    pub fn position_seconds(&self) -> f64 {
        self.stretcher.position_seconds()
    }

    /// Fills `out`, interleaved stereo, with the next block. Answers how many
    /// frames came from the Backing Track: fewer than asked means it ended,
    /// and the rest is silence with the vocal still over it.
    pub fn next(&mut self, out: &mut [f32]) -> Result<usize, StretchError> {
        let frames = out.len() / 2;
        let song_seconds = self.stretcher.position_seconds();
        let channels = self.stretcher.channels();
        let written = if channels == 2 {
            self.stretcher.pull(out)?
        } else {
            self.scratch.resize(frames * channels, 0.0);
            let written = self.stretcher.pull(&mut self.scratch)?;
            for (frame, source) in
                out.as_chunks_mut::<2>().0.iter_mut().zip(self.scratch.chunks_exact(channels)).take(written)
            {
                frame[0] = source[0];
                frame[1] = source[channels - 1];
            }
            written
        };
        out[written * 2..].fill(0.0);
        self.effects.process(&mut out[..written * 2]);
        if let Some(vocal) = self.vocal.as_mut() {
            vocal.mix(out, song_seconds);
        }
        Ok(written)
    }
}

/// Everything a Mix is rendered with, already turned into what the engines take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixSettings {
    pub stretch: Stretch,
    /// The Effects the Effects Target gives the Backing Track.
    pub backing_effects: Effects,
    /// The nudge, both gains, and the Effects the Effects Target gives the vocal.
    pub vocal: VocalMix,
}

/// Offline: a Take's vocal over the whole Backing Track, as the Review
/// screen plays it, at the Backing Track's rate in stereo. The result is
/// exactly the Backing Track's length at the Take's tempo, padded with
/// silence or cut where the stretch lands a little short or long.
///
/// `progress` hears the fraction done now and then; answering false stops
/// the render, and it answers `None`.
pub fn render_mix(
    backing: Audio,
    vocal: Vocal,
    settings: MixSettings,
    mut progress: impl FnMut(f64) -> bool,
) -> Result<Option<Audio>, String> {
    let rate = backing.sample_rate;
    let backing = Arc::new(backing.to_stereo_or_mono());
    let target = (backing.frames() as f64 / settings.stretch.tempo).round() as usize;
    let impulse = Impulse::large_hall(rate)?;
    let stretcher = Stretcher::new(backing, rate, settings.stretch).map_err(|e| format!("stretch: {e:?}"))?;
    let mut effects = EffectsChain::new(impulse.clone(), 2);
    effects.set(settings.backing_effects);
    let mut layer = VocalLayer::new(PreparedVocal::new(vocal, rate)?, impulse);
    layer.set(settings.vocal);
    let mut mixer = Mixer::new(stretcher, effects, Some(layer));

    let mut samples = vec![0.0f32; (target + BLOCK_FRAMES) * 2];
    let mut done = 0;
    let report_every = (rate as usize * 5 / BLOCK_FRAMES).max(1);
    let mut blocks = 0;
    while done < target {
        mixer.next(&mut samples[done * 2..(done + BLOCK_FRAMES) * 2]).map_err(|e| format!("stretch: {e:?}"))?;
        done += BLOCK_FRAMES;
        blocks += 1;
        if blocks % report_every == 0 && !progress(done.min(target) as f64 / target.max(1) as f64) {
            return Ok(None);
        }
    }
    samples.truncate(target * 2);
    Ok(Some(Audio { samples, sample_rate: rate, channels: 2 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Silence with a single loud sample at `at` seconds.
    fn click(seconds: f64, at: f64, channels: usize) -> Audio {
        let frames = (seconds * RATE as f64) as usize;
        let mut samples = vec![0.0; frames * channels];
        let frame = (at * RATE as f64) as usize;
        samples[frame * channels..(frame + 1) * channels].fill(0.9);
        Audio { samples, sample_rate: RATE, channels }
    }

    /// Where the loudest sample of the left channel is, in seconds.
    fn loudest(audio: &Audio, from: f64, to: f64) -> f64 {
        let (from, to) = ((from * RATE as f64) as usize, (to * RATE as f64) as usize);
        let frame = (from..to.min(audio.frames()))
            .max_by(|a, b| audio.samples[a * 2].abs().total_cmp(&audio.samples[b * 2].abs()))
            .unwrap();
        frame as f64 / RATE as f64
    }

    fn settings(tempo: f64, vocal: VocalMix) -> MixSettings {
        MixSettings { stretch: Stretch { semitones: 0.0, tempo }, backing_effects: Effects::NEUTRAL, vocal }
    }

    fn render(backing: Audio, vocal: Vocal, settings: MixSettings) -> Audio {
        render_mix(backing, vocal, settings, |_| true).unwrap().unwrap()
    }

    #[test]
    fn the_mix_is_the_backing_tracks_length_at_the_takes_tempo() {
        let vocal = Vocal { audio: click(0.2, 0.0, 1), start_seconds: 0.0, tempo: 0.8 };
        let mix = render(click(2.0, 1.0, 2), vocal, settings(0.8, VocalMix::default()));
        assert_eq!(mix.frames(), (2.0 * RATE as f64 / 0.8).round() as usize);
        assert_eq!((mix.sample_rate, mix.channels), (RATE, 2));
    }

    #[test]
    fn the_vocal_lands_where_the_song_was_when_it_was_sung() {
        // Sung at 1.5 s into the song, at 80% tempo: both clicks are heard
        // 1.5 / 0.8 s into the Mix.
        let vocal = Vocal { audio: click(0.5, 0.0, 1), start_seconds: 1.5, tempo: 0.8 };
        let backing_only = VocalMix { vocal_gain: 0.0, ..VocalMix::default() };
        let vocal_only = VocalMix { backing_gain: 0.0, ..VocalMix::default() };
        let expected = 1.5 / 0.8;
        let backing = render(click(3.0, 1.5, 2), vocal.clone(), settings(0.8, backing_only));
        let sung = render(click(3.0, 1.5, 2), vocal, settings(0.8, vocal_only));
        assert!((loudest(&backing, 0.5, 3.0) - expected).abs() < 0.02, "backing at {}", loudest(&backing, 0.5, 3.0));
        assert!((loudest(&sung, 0.5, 3.0) - expected).abs() < 0.002, "vocal at {}", loudest(&sung, 0.5, 3.0));
    }

    #[test]
    fn the_nudge_moves_the_vocal_and_the_gains_scale_each_side() {
        let vocal = Vocal { audio: click(0.5, 0.0, 1), start_seconds: 1.0, tempo: 1.0 };
        let mix = VocalMix { nudge_ms: 250, vocal_gain: 0.5, backing_gain: 0.0, effects: Effects::NEUTRAL };
        let heard = render(click(2.0, 0.5, 2), vocal, settings(1.0, mix));
        let at = loudest(&heard, 0.0, 2.0);
        assert!((at - 1.25).abs() < 0.002, "vocal at {at}");
        let peak = heard.samples[(at * RATE as f64).round() as usize * 2];
        assert!((peak - 0.45).abs() < 0.01, "peak {peak}");
    }

    #[test]
    fn a_vocal_running_past_the_song_is_cut_at_its_end() {
        let vocal = Vocal { audio: click(1.0, 0.9, 1), start_seconds: 0.5, tempo: 1.0 };
        let heard = render(click(1.0, 0.1, 2), vocal, settings(1.0, VocalMix::default()));
        assert_eq!(heard.frames(), RATE as usize);
    }

    #[test]
    fn the_live_engines_and_the_render_hear_the_same_blocks() {
        // What a feeder pulls block by block is exactly what the render wrote.
        let vocal = Vocal { audio: click(0.5, 0.1, 1), start_seconds: 0.3, tempo: 1.1 };
        let mix = VocalMix {
            nudge_ms: -40,
            vocal_gain: 1.3,
            backing_gain: 0.7,
            effects: Effects { reverb_amount: 40, lowpass_hz: 5_000 },
        };
        let settings = MixSettings {
            stretch: Stretch { semitones: 2.0, tempo: 1.1 },
            backing_effects: Effects { reverb_amount: 20, lowpass_hz: 20_000 },
            vocal: mix,
        };
        let backing = click(1.0, 0.4, 2);
        let rendered = render(backing.clone(), vocal.clone(), settings);

        let impulse = Impulse::large_hall(RATE).unwrap();
        let stretcher = Stretcher::new(Arc::new(backing), RATE, settings.stretch).unwrap();
        let mut effects = EffectsChain::new(impulse.clone(), 2);
        effects.set(settings.backing_effects);
        let mut layer = VocalLayer::new(PreparedVocal::new(vocal, RATE).unwrap(), impulse);
        layer.set(mix);
        let mut mixer = Mixer::new(stretcher, effects, Some(layer));
        let mut live = Vec::new();
        let mut block = vec![0.0; BLOCK_FRAMES * 2];
        while live.len() < rendered.samples.len() {
            mixer.next(&mut block).unwrap();
            live.extend_from_slice(&block);
        }
        live.truncate(rendered.samples.len());
        assert_eq!(live, rendered.samples);
    }

    #[test]
    fn a_render_asked_to_stop_answers_nothing() {
        let vocal = Vocal { audio: click(0.1, 0.0, 1), start_seconds: 0.0, tempo: 1.0 };
        let stopped = render_mix(click(12.0, 1.0, 2), vocal, settings(1.0, VocalMix::default()), |_| false).unwrap();
        assert!(stopped.is_none());
    }

    #[test]
    fn a_mono_backing_track_is_heard_on_both_sides() {
        let vocal = Vocal { audio: click(0.1, 0.0, 1), start_seconds: 5.0, tempo: 1.0 };
        let heard = render(click(1.0, 0.5, 1), vocal, settings(1.0, VocalMix::default()));
        let at = (loudest(&heard, 0.0, 1.0) * RATE as f64).round() as usize;
        assert!(heard.samples[at * 2] > 0.5);
        assert_eq!(heard.samples[at * 2], heard.samples[at * 2 + 1]);
    }
}
