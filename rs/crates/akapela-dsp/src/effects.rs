//! The Effects: a convolution reverb, then a low-pass, as one chain. The live
//! engines run it after the stretch and the Mix render runs it over the
//! whole Backing Track, so there is no second implementation to drift.
//!
//! The chain is a per-sample state machine. Its output never depends on how
//! the input is cut into calls, so a render is sample-identical to what was
//! heard live with the same settings.
//!
//! The reverb is zero-latency: the impulse response's first block is
//! convolved directly, sample by sample, and the rest is a uniformly
//! partitioned FFT convolution (overlap-save) whose blocks only ever reach
//! output at least a block later, by which time their input is complete.
//! Neither leg normalises the impulse response; like the Nuxt app's, the
//! file itself is scaled for roughly unity convolution gain.

use std::collections::VecDeque;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::Audio;

/// The one impulse response every engine shares: a large hall, stereo, 44.1 kHz.
pub const LARGE_HALL_IR_WAV: &[u8] = include_bytes!("../assets/large-hall-ir.wav");

/// The reverb amount that bypasses it: fully dry.
pub const REVERB_OFF: i32 = 0;
/// The low-pass cutoff that bypasses it: the top of its range.
pub const LOWPASS_OFF_HZ: i32 = 20_000;

/// Samples per partition. The direct head costs this many multiply-adds per
/// sample; the FFT tail runs once per this many samples.
const BLOCK: usize = 256;

/// ffmpeg's `lowpass` default, a Butterworth response, which the Nuxt Mix render used.
const LOWPASS_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Tail samples quieter than this, relative to the loudest, are dropped from
/// the impulse response: far below hearing, and each block of them costs a
/// partition.
const IR_FLOOR: f32 = 1e-4;

/// What the chain is asked for: the Effects half of a singer's Adjustments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effects {
    /// Dry/wet toward the reverberant signal, 0 to 100; 0 bypasses it.
    pub reverb_amount: i32,
    /// Low-pass cutoff in Hz; 20000 bypasses it.
    pub lowpass_hz: i32,
}

impl Default for Effects {
    fn default() -> Self {
        Effects::NEUTRAL
    }
}

impl Effects {
    pub const NEUTRAL: Effects = Effects { reverb_amount: REVERB_OFF, lowpass_hz: LOWPASS_OFF_HZ };

    pub fn reverb_on(self) -> bool {
        self.reverb_amount > REVERB_OFF
    }

    pub fn lowpass_on(self) -> bool {
        self.lowpass_hz < LOWPASS_OFF_HZ
    }

    /// Neither filter is in the signal path.
    pub fn is_neutral(self) -> bool {
        !self.reverb_on() && !self.lowpass_on()
    }
}

/// An impulse response prepared for one output rate: its head as direct
/// taps, its tail as the spectra of its partitions.
pub struct Impulse {
    sample_rate: u32,
    /// Per impulse channel: the first block's taps, reversed for the dot product.
    head: Vec<Vec<f32>>,
    /// Per impulse channel: the spectrum of each later partition, the second first.
    tail: Vec<Vec<Vec<Complex<f32>>>>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

impl std::fmt::Debug for Impulse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Impulse")
            .field("sample_rate", &self.sample_rate)
            .field("partitions", &self.partitions())
            .finish()
    }
}

impl Impulse {
    /// The large hall, resampled to `sample_rate`.
    pub fn large_hall(sample_rate: u32) -> Result<Arc<Impulse>, String> {
        let ir = crate::wav::read_bytes(LARGE_HALL_IR_WAV).map_err(|e| format!("impulse response: {e}"))?;
        Impulse::new(ir, sample_rate)
    }

    pub fn new(ir: Audio, sample_rate: u32) -> Result<Arc<Impulse>, String> {
        let ir = if ir.sample_rate == sample_rate { ir } else { ir.resampled(sample_rate)? };
        let channels = ir.channels.max(1);
        let peak = ir.samples.iter().fold(0f32, |peak, s| peak.max(s.abs()));
        let audible = ir.samples.iter().rposition(|s| s.abs() > peak * IR_FLOOR).map_or(0, |last| last / channels + 1);
        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(2 * BLOCK);
        let inverse = planner.plan_fft_inverse(2 * BLOCK);
        let mut head = Vec::with_capacity(channels);
        let mut tail = Vec::with_capacity(channels);
        for channel in 0..channels {
            let taps: Vec<f32> = (0..audible).map(|frame| ir.samples[frame * channels + channel]).collect();
            let mut first: Vec<f32> = (0..BLOCK).map(|i| taps.get(i).copied().unwrap_or(0.0)).collect();
            first.reverse();
            head.push(first);
            let mut spectra = Vec::new();
            for start in (BLOCK..taps.len()).step_by(BLOCK) {
                let mut frame = vec![0f32; 2 * BLOCK];
                let end = (start + BLOCK).min(taps.len());
                frame[..end - start].copy_from_slice(&taps[start..end]);
                let mut spectrum = forward.make_output_vec();
                forward.process(&mut frame, &mut spectrum).map_err(|e| e.to_string())?;
                spectra.push(spectrum);
            }
            tail.push(spectra);
        }
        Ok(Arc::new(Impulse { sample_rate, head, tail, forward, inverse }))
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn partitions(&self) -> usize {
        self.tail.first().map_or(0, Vec::len)
    }
}

/// One channel's convolution with one impulse channel.
struct Convolver {
    /// The last block of input twice over, so the newest `BLOCK` samples
    /// are always one contiguous slice.
    history: Vec<f32>,
    /// Where the next sample lands in the block being gathered.
    position: usize,
    /// The block being gathered, and the one before it.
    block: Vec<f32>,
    previous: Vec<f32>,
    /// Spectra of the recent input windows, newest first.
    delay_line: VecDeque<Vec<Complex<f32>>>,
    /// The FFT tail's contribution to the block being played.
    tail_out: Vec<f32>,
    frame: Vec<f32>,
    sum: Vec<Complex<f32>>,
    forward_scratch: Vec<Complex<f32>>,
    inverse_scratch: Vec<Complex<f32>>,
    channel: usize,
}

impl Convolver {
    fn new(impulse: &Impulse, channel: usize) -> Convolver {
        let bins = BLOCK + 1;
        Convolver {
            history: vec![0.0; 2 * BLOCK],
            position: 0,
            block: vec![0.0; BLOCK],
            previous: vec![0.0; BLOCK],
            delay_line: VecDeque::with_capacity(impulse.partitions()),
            tail_out: vec![0.0; BLOCK],
            frame: vec![0.0; 2 * BLOCK],
            sum: vec![Complex::default(); bins],
            forward_scratch: impulse.forward.make_scratch_vec(),
            inverse_scratch: impulse.inverse.make_scratch_vec(),
            channel: channel.min(impulse.head.len() - 1),
        }
    }

    fn process(&mut self, impulse: &Impulse, x: f32) -> f32 {
        let p = self.position;
        self.history[p] = x;
        self.history[p + BLOCK] = x;
        let newest = &self.history[p + 1..p + 1 + BLOCK];
        let head: f32 = newest.iter().zip(&impulse.head[self.channel]).map(|(a, b)| a * b).sum();
        let y = head + self.tail_out[p];
        self.block[p] = x;
        self.position += 1;
        if self.position == BLOCK {
            self.position = 0;
            self.next_block(impulse);
        }
        y
    }

    /// The block just gathered joins the delay line, and the tail for the
    /// next block is the sum of every later partition over the windows before it.
    fn next_block(&mut self, impulse: &Impulse) {
        let partitions = &impulse.tail[self.channel];
        std::mem::swap(&mut self.previous, &mut self.block);
        if partitions.is_empty() {
            return;
        }
        self.frame[..BLOCK].copy_from_slice(&self.block);
        self.frame[BLOCK..].copy_from_slice(&self.previous);
        let mut spectrum = if self.delay_line.len() == partitions.len() {
            self.delay_line.pop_back().expect("the delay line is full")
        } else {
            impulse.forward.make_output_vec()
        };
        impulse
            .forward
            .process_with_scratch(&mut self.frame, &mut spectrum, &mut self.forward_scratch)
            .expect("FFT sizes are fixed");
        self.delay_line.push_front(spectrum);

        self.sum.iter_mut().for_each(|bin| *bin = Complex::default());
        for (window, partition) in self.delay_line.iter().zip(partitions) {
            for ((sum, a), b) in self.sum.iter_mut().zip(window).zip(partition) {
                *sum += a * b;
            }
        }
        self.sum[0].im = 0.0;
        self.sum[BLOCK].im = 0.0;
        impulse
            .inverse
            .process_with_scratch(&mut self.sum, &mut self.frame, &mut self.inverse_scratch)
            .expect("FFT sizes are fixed");
        let scale = 1.0 / (2 * BLOCK) as f32;
        for (out, sample) in self.tail_out.iter_mut().zip(&self.frame[BLOCK..]) {
            *out = sample * scale;
        }
    }
}

/// A second-order section (RBJ cookbook). The low-pass is the shape ffmpeg's `lowpass` is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    pub(crate) fn lowpass(hz: f64, sample_rate: u32) -> Biquad {
        let hz = hz.min(sample_rate as f64 * 0.49);
        let w0 = std::f64::consts::TAU * hz / sample_rate as f64;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * LOWPASS_Q);
        let a0 = 1.0 + alpha;
        Biquad {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// The high-pass mirror of `lowpass`, Butterworth too.
    pub(crate) fn highpass(hz: f64, sample_rate: u32) -> Biquad {
        let hz = hz.min(sample_rate as f64 * 0.49);
        let w0 = std::f64::consts::TAU * hz / sample_rate as f64;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * LOWPASS_Q);
        let a0 = 1.0 + alpha;
        Biquad {
            b0: (1.0 + cos) / 2.0 / a0,
            b1: -(1.0 + cos) / a0,
            b2: (1.0 + cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// A bell of `db` around `hz`.
    pub(crate) fn peaking(hz: f64, q: f64, db: f64, sample_rate: u32) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w0 = std::f64::consts::TAU * hz.min(sample_rate as f64 * 0.49) / sample_rate as f64;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Biquad {
            b0: (1.0 + alpha * a) / a0,
            b1: -2.0 * cos / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    /// A shelf of `db` below `hz` (`high` false) or above it, at slope 1.
    pub(crate) fn shelf(high: bool, hz: f64, db: f64, sample_rate: u32) -> Biquad {
        let a = 10f64.powf(db / 40.0);
        let w0 = std::f64::consts::TAU * hz.min(sample_rate as f64 * 0.49) / sample_rate as f64;
        let (sin, cos) = w0.sin_cos();
        // Slope 1: alpha = sin/2 * sqrt(2).
        let alpha = sin / 2.0 * std::f64::consts::SQRT_2;
        let root = 2.0 * a.sqrt() * alpha;
        let sign = if high { -1.0 } else { 1.0 };
        let a0 = (a + 1.0) + sign * (a - 1.0) * cos + root;
        Biquad {
            b0: a * ((a + 1.0) - sign * (a - 1.0) * cos + root) / a0,
            b1: sign * 2.0 * a * ((a - 1.0) - sign * (a + 1.0) * cos) / a0,
            b2: a * ((a + 1.0) - sign * (a - 1.0) * cos - root) / a0,
            a1: -sign * 2.0 * ((a - 1.0) + sign * (a + 1.0) * cos) / a0,
            a2: ((a + 1.0) + sign * (a - 1.0) * cos - root) / a0,
        }
    }
}

/// One channel's filter memory (transposed direct form II).
#[derive(Clone, Copy, Default)]
pub(crate) struct BiquadState {
    pub(crate) z1: f64,
    pub(crate) z2: f64,
}

impl BiquadState {
    pub(crate) fn process(&mut self, f: &Biquad, x: f32) -> f32 {
        let x = x as f64;
        let y = f.b0 * x + self.z1;
        self.z1 = f.b1 * x - f.a1 * y + self.z2;
        self.z2 = f.b2 * x - f.a2 * y;
        y as f32
    }
}

/// The reverb, then the low-pass, over interleaved audio. Each filter is out
/// of the path entirely at its bypassed value, and starts from silence when
/// it comes back in, as the Nuxt app's Web Audio graph did.
pub struct EffectsChain {
    impulse: Arc<Impulse>,
    channels: usize,
    effects: Effects,
    reverb: Option<Vec<Convolver>>,
    lowpass: Option<(Biquad, Vec<BiquadState>)>,
}

impl EffectsChain {
    /// A neutral chain for `channels` channels at the impulse's rate.
    pub fn new(impulse: Arc<Impulse>, channels: usize) -> EffectsChain {
        EffectsChain { impulse, channels: channels.max(1), effects: Effects::NEUTRAL, reverb: None, lowpass: None }
    }

    pub fn effects(&self) -> Effects {
        self.effects
    }

    /// The rate it runs at: its impulse response's.
    pub fn sample_rate(&self) -> u32 {
        self.impulse.sample_rate
    }

    /// Takes effect from the next sample.
    pub fn set(&mut self, effects: Effects) {
        if effects == self.effects {
            return;
        }
        if effects.reverb_on() != self.reverb.is_some() {
            self.reverb =
                effects.reverb_on().then(|| (0..self.channels).map(|c| Convolver::new(&self.impulse, c)).collect());
        }
        if effects.lowpass_on() {
            let filter = Biquad::lowpass(effects.lowpass_hz as f64, self.impulse.sample_rate);
            match self.lowpass.as_mut() {
                Some((current, _)) => *current = filter,
                None => self.lowpass = Some((filter, vec![BiquadState::default(); self.channels])),
            }
        } else {
            self.lowpass = None;
        }
        self.effects = effects;
    }

    /// Runs the chain in place over interleaved samples.
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.effects.is_neutral() {
            return;
        }
        let wet = self.effects.reverb_amount as f32 / 100.0;
        let impulse = &self.impulse;
        for frame in samples.chunks_mut(self.channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                if let Some(reverb) = self.reverb.as_mut() {
                    let reverberant = reverb[channel].process(impulse, *sample);
                    *sample = (1.0 - wet) * *sample + wet * reverberant;
                }
                if let Some((filter, states)) = self.lowpass.as_mut() {
                    *sample = states[channel].process(filter, *sample);
                }
            }
        }
    }
}

/// Offline: the whole of `source` through the chain, as the Mix render does.
/// The impulse must be prepared for `source`'s rate.
pub fn render_effects(source: &Audio, effects: Effects, impulse: Arc<Impulse>) -> Audio {
    let mut chain = EffectsChain::new(impulse, source.channels);
    chain.set(effects);
    let mut out = source.clone();
    chain.process(&mut out.samples);
    out
}

#[cfg(test)]
mod tests;
