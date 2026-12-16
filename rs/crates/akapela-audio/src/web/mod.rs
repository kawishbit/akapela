//! The browser: playback through cpal's AudioWorklet host, with the shared
//! stretch running inside the worklet (wasm threads over shared memory), and
//! capture through `capture-worklet.js`, which only forwards raw samples here.
//!
//! Lives on the page's main thread. Nothing here blocks: the main thread may
//! not wait on an atomic, so the worklet and the page share only atomics.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use akapela_dsp::{Adjustments, Audio, Stretcher};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use wasm_bindgen_futures::JsFuture;

use crate::{Status, Take};

const OUTPUT_RATE: u32 = 48_000;
const CAPTURE_WORKLET: &str = include_str!("capture-worklet.js");

/// Shared between the page and the playback worklet: atomics only.
#[derive(Default)]
struct Playback {
    semitones: AtomicU64,
    tempo: AtomicU64,
    /// Bumped on every change, so the worklet knows to reschedule.
    version: AtomicU64,
    position: AtomicU64,
    finished: AtomicBool,
    /// Errors from cpal's asynchronous worklet setup. Read with `try_lock`.
    error: Mutex<Option<String>>,
}

impl Playback {
    fn store(&self, adjustments: Adjustments) {
        self.semitones.store(adjustments.semitones.to_bits(), Ordering::Relaxed);
        self.tempo.store(adjustments.tempo.to_bits(), Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }
    fn load(&self) -> Adjustments {
        Adjustments {
            semitones: f64::from_bits(self.semitones.load(Ordering::Relaxed)),
            tempo: f64::from_bits(self.tempo.load(Ordering::Relaxed)),
        }
    }
}

#[derive(Default)]
struct Capture {
    rate: u32,
    device: String,
    /// `Some` while recording: the Take so far and where in the backing it began.
    take: Option<(Vec<f32>, f64)>,
    peak: f32,
}

struct Inner {
    backing: RefCell<Option<Arc<Audio>>>,
    adjustments: RefCell<Adjustments>,
    playback: Arc<Playback>,
    stream: RefCell<Option<cpal::Stream>>,
    capture: Rc<RefCell<Capture>>,
    /// Kept alive for as long as the microphone is open.
    mic: RefCell<Option<(web_sys::AudioContext, Closure<dyn FnMut(web_sys::MessageEvent)>)>>,
}

/// The browser engine. Cheap to clone; not `Send`, since it lives on the page.
#[derive(Clone)]
pub struct WebEngine(Rc<Inner>);

impl Default for WebEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WebEngine {
    pub fn new() -> Self {
        let playback = Arc::new(Playback::default());
        playback.store(Adjustments::default());
        WebEngine(Rc::new(Inner {
            backing: RefCell::new(None),
            adjustments: RefCell::new(Adjustments::default()),
            playback,
            stream: RefCell::new(None),
            capture: Rc::new(RefCell::new(Capture::default())),
            mic: RefCell::new(None),
        }))
    }

    pub fn load(&self, backing: Audio) {
        self.stop();
        *self.0.backing.borrow_mut() = Some(Arc::new(backing.to_stereo_or_mono()));
    }

    pub fn adjust(&self, adjustments: Adjustments) {
        *self.0.adjustments.borrow_mut() = adjustments;
        self.0.playback.store(adjustments);
    }

    /// Starts the Backing Track. Call from a click: browsers only start audio
    /// after a user gesture.
    pub fn play(&self) -> Result<(), String> {
        self.stop();
        let backing = self.0.backing.borrow().clone().ok_or("no Backing Track loaded")?;
        let adjustments = *self.0.adjustments.borrow();
        let mut stretcher =
            Stretcher::new(backing.clone(), OUTPUT_RATE, adjustments).map_err(|e| format!("stretch: {e:?}"))?;
        let source_channels = stretcher.channels();
        let shared = self.0.playback.clone();
        shared.finished.store(false, Ordering::Relaxed);
        shared.position.store(0f64.to_bits(), Ordering::Relaxed);
        let mut seen = shared.version.load(Ordering::Acquire);
        // Mono backings are stretched mono and doubled on the way out. Sized
        // for the largest render quantum, so the callback never allocates.
        let mut mono = vec![0.0f32; 4096];

        let host = cpal::host_from_id(cpal::HostId::AudioWorklet).map_err(|e| e.to_string())?;
        let device = host.default_output_device().ok_or("AudioWorklet is unavailable in this browser")?;
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: OUTPUT_RATE,
            buffer_size: cpal::BufferSize::Default,
        };
        let callback_shared = shared.clone();
        let error_shared = shared.clone();
        let stream = device
            .build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _| {
                    // Runs in the AudioWorklet, on the audio rendering thread.
                    let version = callback_shared.version.load(Ordering::Acquire);
                    if version != seen {
                        seen = version;
                        let _ = stretcher.set(callback_shared.load());
                    }
                    let frames = data.len() / 2;
                    let written = if source_channels == 2 {
                        stretcher.pull(data).unwrap_or(0)
                    } else {
                        let n = stretcher.pull(&mut mono[..frames]).unwrap_or(0);
                        for i in 0..n {
                            data[i * 2] = mono[i];
                            data[i * 2 + 1] = mono[i];
                        }
                        n
                    };
                    data[written * 2..].fill(0.0);
                    callback_shared.position.store(stretcher.position_seconds().to_bits(), Ordering::Relaxed);
                    if written < frames {
                        callback_shared.finished.store(true, Ordering::Relaxed);
                    }
                },
                move |e| {
                    if let Ok(mut error) = error_shared.error.lock() {
                        *error = Some(e.to_string());
                    }
                },
                None,
            )
            .map_err(|e| format!("output stream: {e}"))?;
        stream.play().map_err(|e| e.to_string())?;
        *self.0.stream.borrow_mut() = Some(stream);
        Ok(())
    }

    pub fn stop(&self) {
        self.0.stream.borrow_mut().take();
    }

    /// Opens the microphone with the browser's voice processing off (ADR 0006).
    /// Needs a secure context: `https://` or `localhost`.
    pub async fn open_microphone(&self) -> Result<(), String> {
        if self.0.mic.borrow().is_some() {
            return Ok(());
        }
        let js = |e: JsValue| format!("{e:?}");
        let window = web_sys::window().ok_or("no window")?;
        let devices = window.navigator().media_devices().map_err(|_| "microphone needs https or localhost")?;

        let audio = js_sys::Object::new();
        for key in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
            js_sys::Reflect::set(&audio, &key.into(), &JsValue::FALSE).map_err(js)?;
        }
        let constraints = web_sys::MediaStreamConstraints::new();
        constraints.set_audio(&audio);
        let stream: web_sys::MediaStream =
            JsFuture::from(devices.get_user_media_with_constraints(&constraints).map_err(js)?)
                .await
                .map_err(js)?
                .unchecked_into();

        let context = web_sys::AudioContext::new().map_err(js)?;
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("text/javascript");
        let blob = web_sys::Blob::new_with_str_sequence_and_options(
            &js_sys::Array::of1(&CAPTURE_WORKLET.into()),
            &options,
        )
        .map_err(js)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js)?;
        JsFuture::from(context.audio_worklet().map_err(js)?.add_module(&url).map_err(js)?)
            .await
            .map_err(js)?;

        let source = context.create_media_stream_source(&stream).map_err(js)?;
        let node = web_sys::AudioWorkletNode::new(&context, "akapela-capture").map_err(js)?;
        source.connect_with_audio_node(&node).map_err(js)?;
        // Connected so the browser keeps pulling it; it outputs silence.
        node.connect_with_audio_node(&context.destination()).map_err(js)?;

        let capture = self.0.capture.clone();
        let on_samples = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let samples: js_sys::Float32Array = event.data().unchecked_into();
            let mut capture = capture.borrow_mut();
            let mut chunk = vec![0.0f32; samples.length() as usize];
            samples.copy_to(&mut chunk);
            capture.peak = chunk.iter().fold(capture.peak, |peak, s| peak.max(s.abs()));
            if let Some((take, _)) = capture.take.as_mut() {
                take.extend_from_slice(&chunk);
            }
        });
        node.port().map_err(js)?.set_onmessage(Some(on_samples.as_ref().unchecked_ref()));

        {
            let mut capture = self.0.capture.borrow_mut();
            capture.rate = context.sample_rate() as u32;
            capture.device = stream
                .get_audio_tracks()
                .get(0)
                .dyn_into::<web_sys::MediaStreamTrack>()
                .map(|track| track.label())
                .unwrap_or_default();
        }
        *self.0.mic.borrow_mut() = Some((context, on_samples));
        Ok(())
    }

    pub fn record(&self) {
        let position = f64::from_bits(self.0.playback.position.load(Ordering::Relaxed));
        self.0.capture.borrow_mut().take = Some((Vec::new(), position));
    }

    pub fn stop_recording(&self) -> Option<Take> {
        let mut capture = self.0.capture.borrow_mut();
        let rate = capture.rate;
        capture.take.take().map(|(samples, backing_offset_seconds)| Take {
            audio: Audio { samples, sample_rate: rate, channels: 1 },
            backing_offset_seconds,
        })
    }

    pub fn status(&self) -> Status {
        let playback = &self.0.playback;
        let mut capture = self.0.capture.borrow_mut();
        let playing = self.0.stream.borrow().is_some() && !playback.finished.load(Ordering::Relaxed);
        Status {
            output_device: "Browser (AudioWorklet)".into(),
            input_device: capture.device.clone(),
            output_rate: OUTPUT_RATE,
            input_rate: capture.rate,
            playing,
            recording: capture.take.is_some(),
            position_seconds: f64::from_bits(playback.position.load(Ordering::Relaxed)),
            duration_seconds: self.0.backing.borrow().as_ref().map_or(0.0, |b| b.seconds()),
            input_peak: std::mem::take(&mut capture.peak),
            underruns: 0,
            recorded_seconds: capture.take.as_ref().map_or(0.0, |(s, _)| s.len() as f64 / capture.rate.max(1) as f64),
            error: playback.error.try_lock().ok().and_then(|e| e.clone()),
        }
    }
}
