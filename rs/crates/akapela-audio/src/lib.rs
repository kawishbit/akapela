//! The live audio engine: plays the Backing Track through the shared stretch
//! and captures a Take. Two backends behind the same `Status` and `Take`:
//!
//! - `native` (Windows, Linux, macOS, Android) through cpal. No webview audio
//!   is involved, so singing needs no secure context and no permission prompt.
//! - `web` (the browser) through cpal's AudioWorklet host for playback and a
//!   capture worklet for the microphone.
//!
//! Native threads:
//! - the **output callback** only copies from a ring buffer (no FFT, no locks);
//! - a **feeder** thread runs the stretch and keeps that ring buffer full;
//! - the **input callback** only pushes raw samples into a second ring buffer;
//! - a **collector** thread drains it into the Take while recording.
//!
//! The engine is driven by commands, so its handle is `Send` and cheap to
//! clone into any UI framework.

use akapela_dsp::Audio;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::Engine;

#[cfg(target_os = "android")]
pub mod android;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::WebEngine;

/// A recorded Take, mono, at the microphone's own rate (raw PCM, ADR 0006).
#[derive(Clone, Debug)]
pub struct Take {
    pub audio: Audio,
    /// Where in the Backing Track (source seconds) the first sample was sung.
    /// Device latency is not subtracted; the Review screen's nudge does that.
    pub backing_offset_seconds: f64,
}

/// What the UI polls to draw itself.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub output_device: String,
    pub input_device: String,
    pub output_rate: u32,
    pub input_rate: u32,
    pub playing: bool,
    pub recording: bool,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    /// Peak of the microphone over the last poll, 0..=1.
    pub input_peak: f32,
    /// Output callbacks that found the ring buffer short (audible dropouts).
    pub underruns: u64,
    pub recorded_seconds: f64,
    pub error: Option<String>,
}

