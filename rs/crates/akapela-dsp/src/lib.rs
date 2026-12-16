//! The DSP every Akapela platform shares: the live preview (desktop, Android,
//! the browser's AudioWorklet) and the server's Mix render run this same code,
//! so what a singer hears while tweaking is what the render produces.
//!
//! Spike scope: pitch and tempo through `timestretch`, plus WAV I/O. Reverb,
//! the low-pass and mixing come later.

mod stretch;
pub mod wav;

pub use stretch::{Adjustments, StretchError, Stretcher, render};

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
                let samples = self
                    .samples
                    .chunks_exact(n)
                    .flat_map(|frame| [frame[0], frame[1]])
                    .collect();
                Audio { samples, sample_rate: self.sample_rate, channels: 2 }
            }
        }
    }
}
