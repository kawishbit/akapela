//! The DSP every Akapela platform shares: the live preview (desktop, Android,
//! the browser's AudioWorklet) and the server's Mix render run this same code,
//! so what a singer hears while tweaking is what the render produces.
//!
//! Pitch and tempo through `timestretch`, the Effects (reverb and low-pass),
//! a Take's vocal over the Backing Track, the Mix render, resampling and WAV I/O.

pub mod effects;
mod mix;
mod resample;
mod stretch;
pub mod tone;
mod vocal;
pub mod wav;

pub use effects::{Effects, EffectsChain, Impulse, render_effects};
pub use mix::{BLOCK_FRAMES, MemoSettings, MixSettings, Mixer, render_memo, render_mix};
pub use resample::{BACKING_CHANNELS, BACKING_SAMPLE_RATE};
pub use stretch::{Stretch, StretchError, Stretcher, render};
pub use tone::{Tone, ToneChain};
pub use vocal::{PreparedVocal, Vocal, VocalLayer, VocalMix};

/// Interleaved audio held in memory.
#[derive(Clone, Debug)]
pub struct Audio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: usize,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// Down- or up-mixes to mono or stereo, the only layouts the stretch takes.
    pub fn to_stereo_or_mono(self) -> Audio {
        match self.channels {
            1 | 2 => self,
            n => {
                let samples = self.samples.chunks_exact(n).flat_map(|frame| [frame[0], frame[1]]).collect();
                Audio { samples, sample_rate: self.sample_rate, channels: 2 }
            }
        }
    }
}
