//! Bringing any decoded Source to the layout every stored master has: 44.1 kHz
//! stereo (ADR 0016). ffmpeg's `-ac 2 -ar 44100` did this before; rubato's FFT
//! resampler does it here, the same in every build.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

use crate::Audio;

/// The sample rate of every Backing Track, Stem and Mix Akapela stores.
pub const BACKING_SAMPLE_RATE: u32 = 44_100;
/// The channel count of every stored master.
pub const BACKING_CHANNELS: usize = 2;

impl Audio {
    /// Two channels: mono is copied to both sides, and anything wider keeps
    /// its front left and right.
    pub fn to_stereo(self) -> Audio {
        let samples = match self.channels {
            2 => return self,
            1 => self.samples.iter().flat_map(|&s| [s, s]).collect(),
            0 => Vec::new(),
            n => self.samples.chunks_exact(n).flat_map(|frame| [frame[0], frame[1]]).collect(),
        };
        Audio { samples, sample_rate: self.sample_rate, channels: 2 }
    }

    /// The same audio at `rate`, lined up with the original: the resampler's
    /// start-up delay is trimmed, so sample 0 stays sample 0.
    pub fn resampled(self, rate: u32) -> Result<Audio, String> {
        if self.sample_rate == rate || self.frames() == 0 {
            return Ok(Audio { sample_rate: rate, ..self });
        }
        let channels = self.channels.max(1);
        let frames = self.frames();
        let mut resampler = Fft::<f32>::new(self.sample_rate as usize, rate as usize, 1024, channels, FixedSync::Both)
            .map_err(|e| e.to_string())?;
        let input = InterleavedSlice::new(&self.samples, channels, frames).map_err(|e| e.to_string())?;
        let output = resampler.process_all(&input, frames, None).map_err(|e| e.to_string())?;
        Ok(Audio { samples: output.take_data(), sample_rate: rate, channels })
    }

    /// 44.1 kHz stereo, the layout of every stored master.
    pub fn to_backing_layout(self) -> Result<Audio, String> {
        self.to_stereo().resampled(BACKING_SAMPLE_RATE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, seconds: f64, hz: f64) -> Audio {
        let frames = (rate as f64 * seconds) as usize;
        let samples =
            (0..frames).map(|i| (i as f64 / rate as f64 * hz * std::f64::consts::TAU).sin() as f32 * 0.5).collect();
        Audio { samples, sample_rate: rate, channels: 1 }
    }

    #[test]
    fn mono_is_copied_to_both_sides() {
        let audio = Audio { samples: vec![0.1, 0.2], sample_rate: 44_100, channels: 1 }.to_stereo();
        assert_eq!(audio.channels, 2);
        assert_eq!(audio.samples, vec![0.1, 0.1, 0.2, 0.2]);
    }

    #[test]
    fn wider_layouts_keep_front_left_and_right() {
        let audio = Audio { samples: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0], sample_rate: 44_100, channels: 3 }.to_stereo();
        assert_eq!(audio.samples, vec![1.0, 2.0, 4.0, 5.0]);
    }

    #[test]
    fn resampling_keeps_the_duration_and_the_timing() {
        let audio = sine(48_000, 1.0, 440.0).to_backing_layout().unwrap();
        assert_eq!(audio.sample_rate, 44_100);
        assert_eq!(audio.channels, 2);
        assert!((audio.frames() as i64 - 44_100).abs() <= 1, "{} frames", audio.frames());
        // Still a 440 Hz sine starting at zero phase, to within a sample (a
        // 440 Hz sine at this level moves about 0.03 a sample).
        for i in 1000..1100 {
            let expected = (i as f64 / 44_100.0 * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5;
            assert!(
                (audio.samples[i * 2] - expected).abs() < 0.02,
                "frame {i}: {} vs {expected}",
                audio.samples[i * 2]
            );
        }
    }

    #[test]
    fn audio_already_at_the_rate_is_left_alone() {
        let audio = sine(44_100, 0.1, 440.0);
        let samples = audio.samples.clone();
        assert_eq!(audio.resampled(44_100).unwrap().samples, samples);
    }
}
