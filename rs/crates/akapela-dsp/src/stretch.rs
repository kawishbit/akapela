//! Pitch and tempo. One implementation for the live preview and the render.

use std::sync::Arc;

use timestretch::{
    Parameters, PitchRatio, PreparedSession, ProcessStatus, SessionConfig, SessionError, SourceAccess, StreamSession,
    TempoRate,
};

use crate::Audio;

pub type StretchError = SessionError;

/// What the stretcher is asked for: the pitch and tempo half of a singer's
/// Adjustments, which `akapela-core` turns into this.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Pitch shift in semitones, −12..=12.
    pub semitones: f64,
    /// Playback speed: 1.0 unchanged, 0.8 slower, 1.2 faster.
    pub tempo: f64,
}

impl Default for Stretch {
    fn default() -> Self {
        Self { semitones: 0.0, tempo: 1.0 }
    }
}

impl Stretch {
    fn parameters(self) -> Result<Parameters, StretchError> {
        let parameters = Parameters {
            tempo: TempoRate::new(self.tempo)?,
            pitch: PitchRatio::from_semitones(self.semitones)?,
            ..Parameters::default()
        };
        parameters.validate()?;
        Ok(parameters)
    }
}

fn config(source: &Audio, output_sample_rate: u32, adjustments: Stretch) -> Result<SessionConfig, StretchError> {
    Ok(SessionConfig {
        source_sample_rate: source.sample_rate,
        output_sample_rate,
        channels: source.channels,
        source_frames: Some(source.frames() as u64),
        source_access: SourceAccess::Seekable,
        parameters: adjustments.parameters()?,
        ..SessionConfig::default()
    })
}

/// Offline: the whole Backing Track through the stretch, as the Mix render does.
pub fn render(source: &Audio, output_sample_rate: u32, adjustments: Stretch) -> Result<Audio, StretchError> {
    let rendered = timestretch::render(&source.samples, config(source, output_sample_rate, adjustments)?)?;
    Ok(Audio { samples: rendered.samples, sample_rate: output_sample_rate, channels: source.channels })
}

/// Live: pulls stretched audio block by block while the Stretch change.
///
/// Does FFT work, so it belongs on a worker thread that keeps a ring buffer
/// ahead of the audio callback, never in the callback itself.
pub struct Stretcher {
    session: StreamSession,
    source: Arc<Audio>,
    next_command: u64,
    adjustments: Stretch,
}

impl Stretcher {
    pub fn new(source: Arc<Audio>, output_sample_rate: u32, adjustments: Stretch) -> Result<Self, StretchError> {
        let session = PreparedSession::new(config(&source, output_sample_rate, adjustments)?)?.activate();
        Ok(Self { session, source, next_command: 1, adjustments })
    }

    pub fn channels(&self) -> usize {
        self.source.channels
    }

    pub fn adjustments(&self) -> Stretch {
        self.adjustments
    }

    /// Takes effect at the next block the stretch renders.
    pub fn set(&mut self, adjustments: Stretch) -> Result<(), StretchError> {
        let parameters = adjustments.parameters()?;
        let at = self.session.commit_horizon();
        self.session.schedule(self.next_command, at, parameters)?;
        self.next_command += 1;
        self.adjustments = adjustments;
        Ok(())
    }

    /// Source position of the audio most recently handed out, in source frames.
    pub fn position_seconds(&self) -> f64 {
        self.session.position() / self.source.sample_rate as f64
    }

    /// Moves to `seconds` into the source, clamped to it. The next `pull`
    /// starts there, at the Stretch already in force.
    pub fn seek(&mut self, seconds: f64) -> Result<(), StretchError> {
        let frames = self.source.frames() as u64;
        let target = ((seconds.max(0.0) * self.source.sample_rate as f64).round() as u64).min(frames);
        self.session.seek(target)?;
        Ok(())
    }

    pub fn finished(&self) -> bool {
        self.session.finished()
    }

    /// Fills `out` (interleaved) and returns the frames written. Fewer than
    /// asked means the Backing Track ended.
    pub fn pull(&mut self, out: &mut [f32]) -> Result<usize, StretchError> {
        let channels = self.source.channels;
        let wanted = out.len() / channels;
        let mut written = 0;
        // Bounded, so a stalled session can never spin a worker forever.
        for _ in 0..10_000 {
            if written == wanted {
                break;
            }
            let stamp = self.session.read_output(&mut out[written * channels..wanted * channels])?;
            if stamp.frames > 0 {
                // Spike simplification: count audio as consumed once it leaves
                // here. The ring buffer ahead of the device adds a fixed delay
                // that the Take's alignment accounts for separately.
                self.session.acknowledge(stamp.consumed(stamp.frames)?)?;
                written += stamp.frames;
                continue;
            }
            match self.session.advance(8).status {
                ProcessStatus::NeedSource => {
                    let request = self.session.source_request().ok_or(SessionError::InvalidState)?;
                    let start = request.start_frame as usize * channels;
                    let end = (start + request.frames * channels).min(self.source.samples.len());
                    self.session.supply(request, &self.source.samples[start..end])?;
                }
                ProcessStatus::NeedAcknowledgement => while self.session.next_applied().is_some() {},
                ProcessStatus::Fault => return Err(self.session.fault().unwrap_or(SessionError::InvalidState)),
                ProcessStatus::Finished | ProcessStatus::Rendered if self.session.output_ready() == 0 => break,
                ProcessStatus::Paused => break,
                _ => {}
            }
        }
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f32, seconds: f32, sample_rate: u32) -> Arc<Audio> {
        let frames = (seconds * sample_rate as f32) as usize;
        let samples = (0..frames)
            .flat_map(|i| {
                let s = (i as f32 / sample_rate as f32 * frequency * std::f32::consts::TAU).sin() * 0.5;
                [s, s]
            })
            .collect();
        Arc::new(Audio { samples, sample_rate, channels: 2 })
    }

    #[test]
    fn live_pull_matches_requested_tempo() {
        let source = sine(440.0, 2.0, 48_000);
        let mut stretcher = Stretcher::new(source, 48_000, Stretch { semitones: 0.0, tempo: 0.8 }).unwrap();
        let mut block = vec![0.0; 512 * 2];
        let mut total = 0;
        loop {
            let n = stretcher.pull(&mut block).unwrap();
            total += n;
            if n < 512 {
                break;
            }
        }
        // 2 s at 0.8× tempo is 2.5 s of output.
        let seconds = total as f64 / 48_000.0;
        assert!((seconds - 2.5).abs() < 0.1, "got {seconds}s");
    }

    #[test]
    fn seeking_plays_only_what_follows() {
        let source = sine(440.0, 2.0, 48_000);
        let mut stretcher = Stretcher::new(source, 48_000, Stretch::default()).unwrap();
        stretcher.seek(1.5).unwrap();
        let mut block = vec![0.0; 512 * 2];
        let mut total = 0;
        loop {
            let n = stretcher.pull(&mut block).unwrap();
            total += n;
            if n < 512 {
                break;
            }
        }
        let seconds = total as f64 / 48_000.0;
        assert!((seconds - 0.5).abs() < 0.05, "got {seconds}s");
        assert!((stretcher.position_seconds() - 2.0).abs() < 0.01);
    }

    #[test]
    fn seeking_past_the_end_lands_on_it() {
        let source = sine(440.0, 1.0, 48_000);
        let mut stretcher = Stretcher::new(source, 48_000, Stretch::default()).unwrap();
        stretcher.seek(5.0).unwrap();
        let mut block = vec![0.0; 512 * 2];
        assert!(stretcher.pull(&mut block).unwrap() < 512);
    }

    #[test]
    fn adjustments_change_mid_stream() {
        let source = sine(440.0, 1.0, 44_100);
        let mut stretcher = Stretcher::new(source, 48_000, Stretch::default()).unwrap();
        let mut block = vec![0.0; 256 * 2];
        stretcher.pull(&mut block).unwrap();
        stretcher.set(Stretch { semitones: 3.0, tempo: 1.1 }).unwrap();
        while stretcher.pull(&mut block).unwrap() == 256 {}
        assert!(stretcher.finished());
    }
}
