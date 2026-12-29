//! The browser: playback through cpal's AudioWorklet host, with the shared
//! stretch running inside the worklet (wasm threads over shared memory), and
//! capture through `capture-worklet.js`, which only forwards raw samples here.
//!
//! Lives on the page's main thread. Nothing here blocks: the main thread may
//! not wait on an atomic, so the worklet and the page share only atomics.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
};

use akapela_dsp::{Audio, Effects, EffectsChain, Impulse, Mixer, Stretch, Stretcher, Tone, VocalLayer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use wasm_bindgen_futures::JsFuture;

use crate::vocal::{Controls, pack, unpack};
use crate::{InputDevice, MicrophoneError, PreparedVocal, Status, Take, VocalMix};

const OUTPUT_RATE: u32 = 48_000;
const CAPTURE_WORKLET: &str = include_str!("capture-worklet.js");

/// Shared between the page and the playback worklet: atomics only.
struct Playback {
    semitones: AtomicU64,
    tempo: AtomicU64,
    /// Bumped on every change, so the worklet knows to reschedule.
    version: AtomicU64,
    position: AtomicU64,
    finished: AtomicBool,
    /// f32 bits of the output gain: the listener's volume, 0..=1.
    volume: AtomicU32,
    /// The Effects, packed as reverb amount (high half) and low-pass Hz (low half).
    effects: AtomicU64,
    /// Bumped on every change of Effects.
    effects_version: AtomicU64,
    /// A Memo's Tone, packed (`Tone::pack`), and its version.
    tone: AtomicU64,
    tone_version: AtomicU64,
    /// Errors from cpal's asynchronous worklet setup. Read with `try_lock`.
    error: Mutex<Option<String>>,
}

impl Default for Playback {
    fn default() -> Self {
        Playback {
            semitones: AtomicU64::new(0),
            tempo: AtomicU64::new(1f64.to_bits()),
            version: AtomicU64::new(0),
            position: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            volume: AtomicU32::new(1f32.to_bits()),
            effects: AtomicU64::new(pack(Effects::NEUTRAL)),
            effects_version: AtomicU64::new(0),
            tone: AtomicU64::new(Tone::NEUTRAL.pack()),
            tone_version: AtomicU64::new(0),
            error: Mutex::new(None),
        }
    }
}

impl Playback {
    fn store(&self, adjustments: Stretch) {
        self.semitones.store(adjustments.semitones.to_bits(), Ordering::Relaxed);
        self.tempo.store(adjustments.tempo.to_bits(), Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }
    fn load(&self) -> Stretch {
        Stretch {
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
    rms: f32,
}

/// The open microphone: its own AudioContext, where capture and Monitoring run.
struct Mic {
    context: web_sys::AudioContext,
    stream: web_sys::MediaStream,
    monitor: web_sys::GainNode,
    _on_samples: Closure<dyn FnMut(web_sys::MessageEvent)>,
}

impl Drop for Mic {
    fn drop(&mut self) {
        let tracks = self.stream.get_tracks();
        for track in tracks.iter() {
            if let Ok(track) = track.dyn_into::<web_sys::MediaStreamTrack>() {
                track.stop();
            }
        }
        let _ = self.context.close();
    }
}

struct Inner {
    backing: RefCell<Option<Arc<Audio>>>,
    adjustments: RefCell<Stretch>,
    playback: Arc<Playback>,
    stream: RefCell<Option<cpal::Stream>>,
    /// The reverb's impulse response at the output rate, prepared on first play.
    impulse: RefCell<Option<Arc<Impulse>>>,
    /// Where the next `play` starts, in source seconds, while nothing plays.
    resume_at: Cell<f64>,
    capture: Rc<RefCell<Capture>>,
    /// Kept alive for as long as the microphone is open.
    mic: RefCell<Option<Mic>>,
    monitoring: Cell<bool>,
    /// A Take's vocal to play over the Backing Track, from the next `play`.
    vocal: RefCell<Option<Arc<PreparedVocal>>>,
    vocal_controls: Arc<Controls>,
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
        playback.store(Stretch::default());
        WebEngine(Rc::new(Inner {
            backing: RefCell::new(None),
            adjustments: RefCell::new(Stretch::default()),
            playback,
            stream: RefCell::new(None),
            impulse: RefCell::new(None),
            resume_at: Cell::new(0.0),
            capture: Rc::new(RefCell::new(Capture::default())),
            mic: RefCell::new(None),
            monitoring: Cell::new(false),
            vocal: RefCell::new(None),
            vocal_controls: Arc::new(Controls::new()),
        }))
    }

    /// Decodes an audio file with the browser's own decoder, at the rate the
    /// Backing Tracks are stored at.
    pub async fn decode(bytes: Vec<u8>) -> Result<Audio, String> {
        let js = |e: JsValue| format!("{e:?}");
        let context = web_sys::OfflineAudioContext::new_with_number_of_channels_and_length_and_sample_rate(
            2,
            1,
            akapela_dsp::BACKING_SAMPLE_RATE as f32,
        )
        .map_err(js)?;
        let data = js_sys::Uint8Array::from(bytes.as_slice()).buffer();
        let buffer: web_sys::AudioBuffer =
            JsFuture::from(context.decode_audio_data(&data).map_err(js)?).await.map_err(js)?.unchecked_into();
        let channels = buffer.number_of_channels() as usize;
        let planes = (0..channels)
            .map(|channel| buffer.get_channel_data(channel as u32).map_err(js))
            .collect::<Result<Vec<_>, _>>()?;
        let frames = buffer.length() as usize;
        let mut samples = Vec::with_capacity(frames * channels);
        for frame in 0..frames {
            for plane in &planes {
                samples.push(plane[frame]);
            }
        }
        Ok(Audio { samples, sample_rate: buffer.sample_rate() as u32, channels })
    }

    /// Replaces the Backing Track, stopping whatever was playing, at the start.
    pub fn load(&self, backing: Audio) {
        self.stop();
        *self.0.backing.borrow_mut() = Some(Arc::new(backing.to_stereo_or_mono()));
    }

    pub fn adjust(&self, adjustments: Stretch) {
        *self.0.adjustments.borrow_mut() = adjustments;
        self.0.playback.store(adjustments);
    }

    /// The reverb and low-pass on the Backing Track, after the stretch.
    pub fn set_effects(&self, effects: Effects) {
        self.0.playback.effects.store(pack(effects), Ordering::Relaxed);
        self.0.playback.effects_version.fetch_add(1, Ordering::Release);
    }

    /// The high-pass and EQ a Memo plays through, before its Effects.
    pub fn set_tone(&self, tone: Tone) {
        self.0.playback.tone.store(tone.pack(), Ordering::Relaxed);
        self.0.playback.tone_version.fetch_add(1, Ordering::Release);
    }

    /// Monitoring in a browser is the microphone as it is: a Memo Sound is
    /// not heard live there yet.
    pub fn set_monitor_sound(&self, _sound: Option<(Tone, Effects)>) {}

    /// The rate a vocal is prepared at.
    pub fn output_rate(&self) -> u32 {
        OUTPUT_RATE
    }

    /// Plays a Take's vocal over the Backing Track, placed against its song
    /// position, or stops playing one. Heard at once if playing.
    pub fn load_vocal(&self, vocal: Option<Arc<PreparedVocal>>) -> Result<(), String> {
        *self.0.vocal.borrow_mut() = vocal;
        if self.playing() {
            self.pause();
            self.play()?;
        }
        Ok(())
    }

    /// The nudge, the two gains and the vocal's Effects, heard within a block.
    pub fn set_vocal_mix(&self, mix: VocalMix) {
        self.0.vocal_controls.set(mix);
    }

    /// Plays the Backing Track from where it was paused or sought to; from the
    /// start once it has played to the end. Call from a click: browsers only
    /// start audio after a user gesture.
    pub fn play(&self) -> Result<(), String> {
        if self.playing() {
            return Ok(());
        }
        self.pause();
        let backing = self.0.backing.borrow().clone().ok_or("no Backing Track loaded")?;
        let mut from = self.0.resume_at.get();
        if from >= backing.seconds() - 0.05 {
            from = 0.0;
        }
        let adjustments = *self.0.adjustments.borrow();
        let mut stretcher =
            Stretcher::new(backing.clone(), OUTPUT_RATE, adjustments).map_err(|e| format!("stretch: {e:?}"))?;
        if from > 0.0 {
            stretcher.seek(from).map_err(|e| format!("stretch: {e:?}"))?;
        }
        let impulse = match self.0.impulse.borrow().clone() {
            Some(impulse) => impulse,
            None => Impulse::large_hall(OUTPUT_RATE)?,
        };
        *self.0.impulse.borrow_mut() = Some(impulse.clone());
        let voice = self.0.vocal.borrow().clone().map(|vocal| VocalLayer::new(vocal, impulse.clone()));
        let vocal_controls = self.0.vocal_controls.clone();
        let mut seen_vocal = None;
        let mut chain = EffectsChain::new(impulse, 2);
        let shared = self.0.playback.clone();
        chain.set(unpack(shared.effects.load(Ordering::Relaxed)));
        let mut seen_effects = shared.effects_version.load(Ordering::Acquire);
        let mut seen_tone = shared.tone_version.load(Ordering::Acquire);
        shared.finished.store(false, Ordering::Relaxed);
        shared.position.store(from.to_bits(), Ordering::Relaxed);
        let mut seen = shared.version.load(Ordering::Acquire);
        // The same block the Mix render writes (akapela_dsp::Mixer).
        let mut mixer = Mixer::new(stretcher, chain, voice);
        mixer.tone().set(Tone::unpack(shared.tone.load(Ordering::Relaxed)));

        let host = cpal::host_from_id(cpal::HostId::AudioWorklet).map_err(|e| e.to_string())?;
        let device = host.default_output_device().ok_or("AudioWorklet is unavailable in this browser")?;
        let config =
            cpal::StreamConfig { channels: 2, sample_rate: OUTPUT_RATE, buffer_size: cpal::BufferSize::Default };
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
                        let _ = mixer.stretcher().set(callback_shared.load());
                    }
                    let frames = data.len() / 2;
                    let effects_version = callback_shared.effects_version.load(Ordering::Acquire);
                    if effects_version != seen_effects {
                        seen_effects = effects_version;
                        mixer.effects().set(unpack(callback_shared.effects.load(Ordering::Relaxed)));
                    }
                    let tone_version = callback_shared.tone_version.load(Ordering::Acquire);
                    if tone_version != seen_tone {
                        seen_tone = tone_version;
                        mixer.tone().set(Tone::unpack(callback_shared.tone.load(Ordering::Relaxed)));
                    }
                    if let Some(layer) = mixer.vocal() {
                        vocal_controls.sync(&mut seen_vocal, layer);
                    }
                    let written = mixer.next(data).unwrap_or(0);
                    let gain = f32::from_bits(callback_shared.volume.load(Ordering::Relaxed));
                    if gain != 1.0 {
                        data.iter_mut().for_each(|sample| *sample *= gain);
                    }
                    callback_shared.position.store(mixer.position_seconds().to_bits(), Ordering::Relaxed);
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

    fn playing(&self) -> bool {
        self.0.stream.borrow().is_some() && !self.0.playback.finished.load(Ordering::Relaxed)
    }

    /// Stops, keeping the position for the next `play`.
    pub fn pause(&self) {
        if self.0.stream.borrow_mut().take().is_some() {
            self.0.resume_at.set(f64::from_bits(self.0.playback.position.load(Ordering::Relaxed)));
        }
    }

    /// Stops and goes back to the start.
    pub fn stop(&self) {
        self.0.stream.borrow_mut().take();
        self.0.resume_at.set(0.0);
    }

    /// Moves to `seconds` into the Backing Track, playing on from there if it was playing.
    pub fn seek(&self, seconds: f64) -> Result<(), String> {
        let duration = self.0.backing.borrow().as_ref().map_or(0.0, |b| b.seconds());
        let was_playing = self.playing();
        self.0.stream.borrow_mut().take();
        self.0.resume_at.set(seconds.clamp(0.0, duration));
        if was_playing { self.play() } else { Ok(()) }
    }

    /// The listener's volume, 0..=1, heard at once: a gain on the output, not a restart.
    pub fn set_volume(&self, volume: f32) {
        self.0.playback.volume.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Opens the microphone `device_id`, or the browser's choice, closing
    /// any other first. The browser's echo cancellation, noise suppression
    /// and auto gain go on or off together with `processing` (ADR 0006).
    /// Answers with the id of the device opened. Needs a secure context:
    /// `https://` or `localhost`.
    pub async fn open_microphone(
        &self,
        device_id: Option<&str>,
        processing: bool,
    ) -> Result<Option<String>, MicrophoneError> {
        let failed = |e: JsValue| MicrophoneError::Failed(format!("{e:?}"));
        let window = web_sys::window().ok_or(MicrophoneError::Failed("no window".into()))?;
        let devices = window
            .navigator()
            .media_devices()
            .map_err(|_| MicrophoneError::Failed("The microphone needs https or localhost.".into()))?;

        let audio = js_sys::Object::new();
        for key in ["echoCancellation", "noiseSuppression", "autoGainControl"] {
            js_sys::Reflect::set(&audio, &key.into(), &JsValue::from_bool(processing)).map_err(failed)?;
        }
        if let Some(id) = device_id {
            let exact = js_sys::Object::new();
            js_sys::Reflect::set(&exact, &"exact".into(), &id.into()).map_err(failed)?;
            js_sys::Reflect::set(&audio, &"deviceId".into(), &exact).map_err(failed)?;
        }
        let constraints = web_sys::MediaStreamConstraints::new();
        constraints.set_audio(&audio);
        let stream: web_sys::MediaStream =
            JsFuture::from(devices.get_user_media_with_constraints(&constraints).map_err(failed)?)
                .await
                .map_err(microphone_error)?
                .unchecked_into();
        // Only now: a refusal leaves the microphone that was open, open.
        self.0.mic.borrow_mut().take();

        let context = web_sys::AudioContext::new().map_err(failed)?;
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("text/javascript");
        let blob =
            web_sys::Blob::new_with_str_sequence_and_options(&js_sys::Array::of1(&CAPTURE_WORKLET.into()), &options)
                .map_err(failed)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(failed)?;
        JsFuture::from(context.audio_worklet().map_err(failed)?.add_module(&url).map_err(failed)?)
            .await
            .map_err(failed)?;

        let source = context.create_media_stream_source(&stream).map_err(failed)?;
        let node = web_sys::AudioWorkletNode::new(&context, "akapela-capture").map_err(failed)?;
        source.connect_with_audio_node(&node).map_err(failed)?;
        // Connected so the browser keeps pulling it; it outputs silence.
        node.connect_with_audio_node(&context.destination()).map_err(failed)?;
        // Monitoring: the microphone, dry, to the speakers, at no gain until asked.
        let monitor = context.create_gain().map_err(failed)?;
        monitor.gain().set_value(if self.0.monitoring.get() { 1.0 } else { 0.0 });
        source.connect_with_audio_node(&monitor).map_err(failed)?;
        monitor.connect_with_audio_node(&context.destination()).map_err(failed)?;

        let capture = self.0.capture.clone();
        let on_samples = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let samples: js_sys::Float32Array = event.data().unchecked_into();
            let mut capture = capture.borrow_mut();
            let mut chunk = vec![0.0f32; samples.length() as usize];
            samples.copy_to(&mut chunk);
            capture.peak = chunk.iter().fold(capture.peak, |peak, s| peak.max(s.abs()));
            if !chunk.is_empty() {
                let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt();
                capture.rms = capture.rms.max(rms);
            }
            if let Some((take, _)) = capture.take.as_mut() {
                take.extend_from_slice(&chunk);
            }
        });
        node.port().map_err(failed)?.set_onmessage(Some(on_samples.as_ref().unchecked_ref()));

        let track = stream.get_audio_tracks().get(0).dyn_into::<web_sys::MediaStreamTrack>().ok();
        let opened = track.as_ref().and_then(|track| {
            js_sys::Reflect::get(&track.get_settings(), &"deviceId".into()).ok().and_then(|id| id.as_string())
        });
        {
            let mut capture = self.0.capture.borrow_mut();
            capture.rate = context.sample_rate() as u32;
            capture.device = track.map(|track| track.label()).unwrap_or_default();
        }
        *self.0.mic.borrow_mut() = Some(Mic { context, stream, monitor, _on_samples: on_samples });
        Ok(opened.or(device_id.map(str::to_owned)))
    }

    /// Lets the microphone go: the browser stops showing it in use.
    pub fn close_microphone(&self) {
        self.0.capture.borrow_mut().take = None;
        self.0.mic.borrow_mut().take();
    }

    /// Hears the microphone through the speakers, dry, as it is sung.
    pub fn set_monitoring(&self, on: bool) {
        self.0.monitoring.set(on);
        if let Some(mic) = self.0.mic.borrow().as_ref() {
            mic.monitor.gain().set_value(if on { 1.0 } else { 0.0 });
        }
    }

    /// The microphones the browser offers. Their names show only once the
    /// microphone has been allowed.
    pub async fn input_devices() -> Vec<InputDevice> {
        let Some(devices) = web_sys::window().and_then(|window| window.navigator().media_devices().ok()) else {
            return Vec::new();
        };
        let Ok(promise) = devices.enumerate_devices() else { return Vec::new() };
        let Ok(list) = JsFuture::from(promise).await else { return Vec::new() };
        let text = |device: &JsValue, key: &str| {
            js_sys::Reflect::get(device, &key.into()).ok().and_then(|v| v.as_string()).unwrap_or_default()
        };
        js_sys::Array::from(&list)
            .iter()
            .filter(|device| text(device, "kind") == "audioinput")
            .map(|device| InputDevice { id: text(&device, "deviceId"), label: text(&device, "label") })
            .collect()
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
        let playing = self.playing();
        let position_seconds = if self.0.stream.borrow().is_some() {
            f64::from_bits(playback.position.load(Ordering::Relaxed))
        } else {
            self.0.resume_at.get()
        };
        Status {
            output_device: "Browser (AudioWorklet)".into(),
            input_device: capture.device.clone(),
            output_rate: OUTPUT_RATE,
            input_rate: capture.rate,
            playing,
            recording: capture.take.is_some(),
            position_seconds,
            duration_seconds: self.0.backing.borrow().as_ref().map_or(0.0, |b| b.seconds()),
            input_peak: std::mem::take(&mut capture.peak),
            input_rms: std::mem::take(&mut capture.rms),
            input_error: None,
            can_monitor: self.0.mic.borrow().is_some(),
            underruns: 0,
            recorded_seconds: capture.take.as_ref().map_or(0.0, |(s, _)| s.len() as f64 / capture.rate.max(1) as f64),
            error: playback.error.try_lock().ok().and_then(|e| e.clone()),
        }
    }
}

/// A `getUserMedia` refusal, by the DOMException's name.
fn microphone_error(error: JsValue) -> MicrophoneError {
    let name = js_sys::Reflect::get(&error, &"name".into()).ok().and_then(|n| n.as_string()).unwrap_or_default();
    match name.as_str() {
        "NotAllowedError" | "SecurityError" => MicrophoneError::Refused,
        "NotFoundError" | "OverconstrainedError" => MicrophoneError::NotFound,
        _ => MicrophoneError::Failed(format!("{error:?}")),
    }
}
