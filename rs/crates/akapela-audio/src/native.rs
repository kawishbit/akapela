//! Native platforms: Windows, Linux, macOS, Android, through cpal.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use akapela_dsp::{Audio, BLOCK_FRAMES, Effects, EffectsChain, Impulse, Mixer, Stretch, Stretcher, Tone, VocalLayer};

use crate::vocal::Controls;
use crate::{InputDevice, PreparedVocal, Status, Take, VocalMix};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// About 170 ms at 48 kHz stereo: enough slack for the feeder's FFT bursts.
const OUTPUT_RING_SAMPLES: usize = 16_384;
const INPUT_RING_SAMPLES: usize = 96_000;
/// Monitoring's ring: room for bursts, never played more than slack late.
const MONITOR_RING_SAMPLES: usize = 8_192;
/// About 40 ms at 48 kHz.
const MONITOR_SLACK_SAMPLES: usize = 2_048;

enum Command {
    Load(Arc<Audio>, Stretch),
    Play,
    Pause,
    Stop,
    Seek(f64),
    Adjust(Stretch),
    Effects(Effects),
    Tone(Tone),
    /// What Monitoring goes through while nothing plays, or straight through.
    MonitorSound(Option<(Tone, Effects)>),
    Record,
    StopRecording(mpsc::Sender<Option<Take>>),
    /// Opens another microphone, by its name; `None` is the system's default.
    SelectInput(Option<String>),
    /// A Take's vocal to play over the Backing Track, or none.
    Vocal(Option<Arc<PreparedVocal>>),
}

#[derive(Clone)]
pub struct Engine {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
}

struct Shared {
    status: Mutex<Status>,
    /// f32 bits of the input peak since the last `status()` read.
    input_peak: AtomicU32,
    underruns: AtomicU64,
    /// True while a feeder is supplying audio; a short ring only counts as an
    /// underrun then, not while idle.
    feeding: AtomicBool,
    /// f32 bits of the output gain: the listener's volume, 0..=1.
    volume: AtomicU32,
    /// Set when what is queued for the device is stale (a pause or a seek),
    /// so the output callback drops it rather than playing it out.
    flush: AtomicBool,
    /// Whether the singer hears their own microphone through the output.
    monitoring: AtomicBool,
    /// Set while Monitoring goes through a Memo Sound on the engine thread
    /// rather than straight from the microphone to the output.
    monitor_processed: AtomicBool,
    /// f32 bits of the RMS of the input since the last `status()` read.
    input_rms: AtomicU32,
    /// How a Take's vocal is balanced against the Backing Track.
    vocal: Arc<Controls>,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            status: Mutex::default(),
            input_peak: AtomicU32::new(0),
            underruns: AtomicU64::new(0),
            feeding: AtomicBool::new(false),
            volume: AtomicU32::new(1f32.to_bits()),
            flush: AtomicBool::new(false),
            monitoring: AtomicBool::new(false),
            monitor_processed: AtomicBool::new(false),
            input_rms: AtomicU32::new(0),
            vocal: Arc::new(Controls::new()),
        }
    }
}

impl Engine {
    /// Opens the default output and input devices and starts the engine thread.
    pub fn start() -> Engine {
        let (commands, receiver) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        thread::Builder::new()
            .name("akapela-audio".into())
            .spawn(move || {
                if let Err(error) = run(receiver, &thread_shared) {
                    thread_shared.status.lock().unwrap().error = Some(error);
                }
            })
            .expect("spawn audio thread");
        Engine { commands, shared }
    }

    /// Replaces the Backing Track, stopping whatever was playing, at the start.
    pub fn load(&self, backing: Audio, adjustments: Stretch) {
        let _ = self.commands.send(Command::Load(Arc::new(backing.to_stereo_or_mono()), adjustments));
    }
    /// Plays from where it was paused or sought to; from the start once it
    /// has played to the end.
    pub fn play(&self) {
        let _ = self.commands.send(Command::Play);
    }
    /// Stops, keeping the position for the next `play`.
    pub fn pause(&self) {
        let _ = self.commands.send(Command::Pause);
    }
    /// Stops and goes back to the start.
    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }
    /// Moves to `seconds` into the Backing Track, playing on from there if it was playing.
    pub fn seek(&self, seconds: f64) {
        let _ = self.commands.send(Command::Seek(seconds));
    }
    /// The reverb and low-pass on the Backing Track, after the stretch.
    pub fn set_effects(&self, effects: Effects) {
        let _ = self.commands.send(Command::Effects(effects));
    }

    /// The high-pass and EQ a Memo plays through, before its Effects.
    pub fn set_tone(&self, tone: Tone) {
        let _ = self.commands.send(Command::Tone(tone));
    }

    /// Monitoring through a Memo Sound's Tone and Effects while nothing
    /// plays, as a Memo is recorded; `None` is the microphone as it is.
    /// Pitch is not heard live.
    pub fn set_monitor_sound(&self, sound: Option<(Tone, Effects)>) {
        let _ = self.commands.send(Command::MonitorSound(sound));
    }
    /// The listener's volume, 0..=1, heard at once: a gain on the output, not a restart.
    pub fn set_volume(&self, volume: f32) {
        self.shared.volume.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    pub fn adjust(&self, adjustments: Stretch) {
        let _ = self.commands.send(Command::Adjust(adjustments));
    }
    pub fn record(&self) {
        let _ = self.commands.send(Command::Record);
    }
    /// Hears the microphone through the output, dry and at once. Only while
    /// the microphone and the output run at one rate; see `Status::can_monitor`.
    pub fn set_monitoring(&self, on: bool) {
        self.shared.monitoring.store(on, Ordering::Relaxed);
    }
    /// Switches to another microphone, by the name `input_devices` gave it;
    /// `None` is the system's default.
    pub fn select_input(&self, name: Option<String>) {
        let _ = self.commands.send(Command::SelectInput(name));
    }
    /// Every microphone the system offers, by name. Blocks while the system lists them.
    pub fn input_devices() -> Vec<InputDevice> {
        let host = cpal::default_host();
        let Ok(devices) = host.input_devices() else { return Vec::new() };
        devices
            .filter_map(|device| device.description().ok().map(|d| d.to_string()))
            .map(|name| InputDevice { id: name.clone(), label: name })
            .collect()
    }
    /// The rate a vocal is prepared at; 0 until the output is open.
    pub fn output_rate(&self) -> u32 {
        self.shared.status.lock().unwrap().output_rate
    }
    /// Plays a Take's vocal over the Backing Track, placed against its song
    /// position, or stops playing one. Heard from the next block if playing.
    pub fn load_vocal(&self, vocal: Option<Arc<PreparedVocal>>) {
        let _ = self.commands.send(Command::Vocal(vocal));
    }
    /// The nudge, the two gains and the vocal's Effects, heard within a block.
    pub fn set_vocal_mix(&self, mix: VocalMix) {
        self.shared.vocal.set(mix);
    }
    /// Ends the Take. Blocks briefly while the last buffered samples arrive.
    pub fn stop_recording(&self) -> Option<Take> {
        let (reply, response) = mpsc::channel();
        self.commands.send(Command::StopRecording(reply)).ok()?;
        response.recv_timeout(Duration::from_secs(2)).ok().flatten()
    }

    pub fn status(&self) -> Status {
        let mut status = self.shared.status.lock().unwrap().clone();
        status.input_peak = f32::from_bits(self.shared.input_peak.swap(0, Ordering::Relaxed));
        status.input_rms = f32::from_bits(self.shared.input_rms.swap(0, Ordering::Relaxed));
        status.can_monitor = status.input_rate != 0 && status.input_rate == status.output_rate;
        status.underruns = self.shared.underruns.load(Ordering::Relaxed);
        status
    }
}

/// State the feeder thread owns while a Backing Track plays.
struct Playback {
    stop: Arc<AtomicBool>,
    adjust: mpsc::Sender<Stretch>,
    effects: mpsc::Sender<Effects>,
    tone: mpsc::Sender<Tone>,
    /// Source position in seconds, as f64 bits.
    position: Arc<AtomicU64>,
    feeder: thread::JoinHandle<()>,
}

/// The microphone while it is open: its stream, the samples it captures, and its rate.
struct Input {
    _stream: cpal::Stream,
    samples: rtrb::Consumer<f32>,
    rate: u32,
}

/// Opens the microphone called `name`, or the system's default. Its callback
/// keeps channel 0 only, tracks the level, and feeds Monitoring.
fn open_input(
    host: &cpal::Host,
    name: Option<&str>,
    shared: &Arc<Shared>,
    monitor: &Arc<Mutex<rtrb::Producer<f32>>>,
) -> Result<Input, String> {
    let device = match name {
        Some(name) => host
            .input_devices()
            .map_err(|e| e.to_string())?
            .find(|device| device.description().is_ok_and(|d| d.to_string() == name))
            .or_else(|| host.default_input_device()),
        None => host.default_input_device(),
    }
    .ok_or("no input device (microphone)")?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let (mut producer, samples) = rtrb::RingBuffer::<f32>::new(INPUT_RING_SAMPLES);
    let (in_shared, monitor) = (shared.clone(), monitor.clone());
    let stream = device
        .build_input_stream::<f32, _, _>(
            config.config(),
            move |data: &[f32], _| {
                let monitoring = in_shared.monitoring.load(Ordering::Relaxed)
                    && !in_shared.monitor_processed.load(Ordering::Relaxed);
                let mut monitor = if monitoring { monitor.try_lock().ok() } else { None };
                let (mut peak, mut squares, mut n) = (0.0f32, 0.0f32, 0usize);
                for frame in data.chunks(channels) {
                    let sample = frame[0];
                    peak = peak.max(sample.abs());
                    squares += sample * sample;
                    n += 1;
                    let _ = producer.push(sample);
                    if let Some(monitor) = monitor.as_mut() {
                        let _ = monitor.push(sample);
                    }
                }
                in_shared.input_peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
                let rms = if n > 0 { (squares / n as f32).sqrt() } else { 0.0 };
                in_shared.input_rms.fetch_max(rms.to_bits(), Ordering::Relaxed);
            },
            |e| eprintln!("input stream: {e}"),
            None,
        )
        .map_err(|e| format!("input stream: {e}"))?;
    stream.play().map_err(|e| e.to_string())?;
    let mut status = shared.status.lock().unwrap();
    status.input_device = device.description().map(|d| d.to_string()).unwrap_or_default();
    status.input_rate = rate;
    status.input_error = None;
    Ok(Input { _stream: stream, samples, rate })
}

fn run(commands: mpsc::Receiver<Command>, shared: &Arc<Shared>) -> Result<(), String> {
    let host = cpal::default_host();
    let output = host.default_output_device().ok_or("no output device")?;
    let output_config = output.default_output_config().map_err(|e| e.to_string())?;
    let output_rate = output_config.sample_rate();
    let output_channels = output_config.channels() as usize;

    {
        let mut status = shared.status.lock().unwrap();
        status.output_device = output.description().map(|d| d.to_string()).unwrap_or_default();
        status.output_rate = output_rate;
    }

    // Monitoring: the microphone, dry, straight into the output callback.
    let (monitor_producer, mut monitor_consumer) = rtrb::RingBuffer::<f32>::new(MONITOR_RING_SAMPLES);
    let monitor_producer = Arc::new(Mutex::new(monitor_producer));

    // Output: the callback copies stereo frames out of the ring, mapped to
    // however many channels the device has. Silence when the ring is short.
    let (mut out_producer, mut out_consumer) = rtrb::RingBuffer::<f32>::new(OUTPUT_RING_SAMPLES);
    let out_shared = shared.clone();
    let output_stream = output
        .build_output_stream::<f32, _, _>(
            output_config.config(),
            move |data: &mut [f32], _| {
                if out_shared.flush.swap(false, Ordering::Relaxed) {
                    while out_consumer.pop().is_ok() {}
                }
                let gain = f32::from_bits(out_shared.volume.load(Ordering::Relaxed));
                let monitoring = out_shared.monitoring.load(Ordering::Relaxed)
                    && !out_shared.monitor_processed.load(Ordering::Relaxed);
                if !monitoring {
                    while monitor_consumer.pop().is_ok() {}
                }
                let mut short = false;
                for frame in data.chunks_mut(output_channels) {
                    let (l, r) = match (out_consumer.pop(), out_consumer.pop()) {
                        (Ok(l), Ok(r)) => (l, r),
                        _ => {
                            short = true;
                            (0.0, 0.0)
                        }
                    };
                    let voice = if monitoring { monitor_consumer.pop().unwrap_or(0.0) } else { 0.0 };
                    for (ch, sample) in frame.iter_mut().enumerate() {
                        *sample = gain * if ch % 2 == 0 { l } else { r } + voice;
                    }
                }
                // Never let Monitoring fall behind the voice: what is left over is late.
                if monitor_consumer.slots() > MONITOR_SLACK_SAMPLES {
                    while monitor_consumer.slots() > MONITOR_SLACK_SAMPLES / 2 {
                        let _ = monitor_consumer.pop();
                    }
                }
                if short && out_shared.feeding.load(Ordering::Relaxed) {
                    out_shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
            },
            |e| eprintln!("output stream: {e}"),
            None,
        )
        .map_err(|e| format!("output stream: {e}"))?;
    output_stream.play().map_err(|e| e.to_string())?;

    // The microphone is optional: without one the Backing Track still plays.
    let mut input = match open_input(&host, None, shared, &monitor_producer) {
        Ok(input) => Some(input),
        Err(error) => {
            shared.status.lock().unwrap().input_error = Some(error);
            None
        }
    };

    // The output ring producer moves into whichever feeder is running; it
    // comes back through this channel when that feeder stops.
    let (producer_back, producer_home) = mpsc::channel::<rtrb::Producer<f32>>();
    let mut idle_producer = Some({
        // Start with silence so the device is warmed up.
        let _ = out_producer.push(0.0);
        out_producer
    });

    let mut backing: Option<(Arc<Audio>, Stretch)> = None;
    // The reverb's impulse response, prepared once for the device's rate.
    let impulse = Impulse::large_hall(output_rate)?;
    let mut effects = Effects::NEUTRAL;
    let mut tone = Tone::NEUTRAL;
    let mut playback: Option<Playback> = None;
    let mut vocal: Option<Arc<PreparedVocal>> = None;
    // Where the next `Play` starts, in source seconds.
    let mut resume_at = 0.0f64;
    let mut take: Option<(Vec<f32>, f64)> = None;
    // Monitoring through a Memo Sound: its Tone and Effects, in stereo at the output's rate.
    let mut monitor_sound: Option<(akapela_dsp::ToneChain, EffectsChain)> = None;
    let mut monitor_block: Vec<f32> = Vec::with_capacity(8_192);

    loop {
        // Drain the microphone every tick, keeping samples only while recording.
        let processed = monitor_sound.is_some()
            && shared.monitoring.load(Ordering::Relaxed)
            && idle_producer.is_some()
            && input.as_ref().is_some_and(|input| input.rate == output_rate);
        shared.monitor_processed.store(processed, Ordering::Relaxed);
        if let Some(input) = input.as_mut() {
            monitor_block.clear();
            while let Ok(sample) = input.samples.pop() {
                if let Some((samples, _)) = take.as_mut() {
                    samples.push(sample);
                }
                if processed {
                    monitor_block.extend_from_slice(&[sample, sample]);
                }
            }
            if let (true, Some((tone, chain)), Some(producer)) =
                (processed, monitor_sound.as_mut(), idle_producer.as_mut())
            {
                tone.process(&mut monitor_block);
                chain.process(&mut monitor_block);
                for &sample in &monitor_block {
                    let _ = producer.push(sample);
                }
            }
        }
        let input_rate = input.as_ref().map_or(0, |input| input.rate);

        let position =
            playback.as_ref().map(|p| f64::from_bits(p.position.load(Ordering::Relaxed))).unwrap_or(resume_at);
        if let Some(p) = playback.as_ref().filter(|p| p.feeder.is_finished()) {
            p.stop.store(true, Ordering::Relaxed);
            playback = None;
            idle_producer = producer_home.recv().ok();
            resume_at = position;
        }
        {
            let mut status = shared.status.lock().unwrap();
            status.playing = playback.is_some();
            status.position_seconds = position;
            status.recording = take.is_some();
            status.recorded_seconds = take.as_ref().map_or(0.0, |(s, _)| s.len() as f64 / input_rate.max(1) as f64);
        }

        let tick = if processed { 3 } else { 10 };
        let command = match commands.recv_timeout(Duration::from_millis(tick)) {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        };
        match command {
            Command::Load(audio, adjustments) => {
                if let Some(producer) = halt(&mut playback, &producer_home, shared) {
                    idle_producer = Some(producer);
                }
                shared.status.lock().unwrap().duration_seconds = audio.seconds();
                backing = Some((audio, adjustments));
                resume_at = 0.0;
            }
            Command::Play => {
                let (Some((audio, adjustments)), Some(producer)) = (backing.clone(), idle_producer.take()) else {
                    continue;
                };
                // Played to the end: Play is from the top again.
                if resume_at >= audio.seconds() - 0.05 {
                    resume_at = 0.0;
                }
                match start_playback(audio, output_rate, adjustments, resume_at) {
                    Ok(stretcher) => {
                        playback = Some(spawn_feeder(
                            stretcher,
                            chain(&impulse, effects),
                            tone,
                            voice(&vocal, &impulse),
                            producer,
                            producer_back.clone(),
                            shared.clone(),
                        ))
                    }
                    Err(error) => {
                        shared.status.lock().unwrap().error = Some(format!("stretch: {error:?}"));
                        idle_producer = Some(producer);
                    }
                }
            }
            Command::Pause => {
                let at = playback.as_ref().map(|p| f64::from_bits(p.position.load(Ordering::Relaxed)));
                if let Some(producer) = halt(&mut playback, &producer_home, shared) {
                    idle_producer = Some(producer);
                    resume_at = at.unwrap_or(resume_at);
                }
            }
            Command::Stop => {
                if let Some(producer) = halt(&mut playback, &producer_home, shared) {
                    idle_producer = Some(producer);
                }
                resume_at = 0.0;
            }
            Command::Seek(seconds) => {
                let duration = backing.as_ref().map_or(0.0, |(audio, _)| audio.seconds());
                resume_at = seconds.clamp(0.0, duration);
                let Some(producer) = halt(&mut playback, &producer_home, shared) else { continue };
                let (audio, adjustments) = backing.clone().expect("playing means a Backing Track is loaded");
                match start_playback(audio, output_rate, adjustments, resume_at) {
                    Ok(stretcher) => {
                        playback = Some(spawn_feeder(
                            stretcher,
                            chain(&impulse, effects),
                            tone,
                            voice(&vocal, &impulse),
                            producer,
                            producer_back.clone(),
                            shared.clone(),
                        ))
                    }
                    Err(error) => {
                        shared.status.lock().unwrap().error = Some(format!("stretch: {error:?}"));
                        idle_producer = Some(producer);
                    }
                }
            }
            Command::Adjust(adjustments) => {
                if let Some((_, current)) = backing.as_mut() {
                    *current = adjustments;
                }
                if let Some(p) = playback.as_ref() {
                    let _ = p.adjust.send(adjustments);
                }
            }
            Command::Effects(next) => {
                effects = next;
                if let Some(p) = playback.as_ref() {
                    let _ = p.effects.send(next);
                }
            }
            Command::MonitorSound(next) => {
                monitor_sound = next.map(|(next_tone, next_effects)| {
                    let mut tone_chain = akapela_dsp::ToneChain::new(output_rate, 2);
                    tone_chain.set(next_tone);
                    (tone_chain, chain(&impulse, next_effects))
                });
            }
            Command::Tone(next) => {
                tone = next;
                if let Some(p) = playback.as_ref() {
                    let _ = p.tone.send(next);
                }
            }
            Command::Record => {
                let Some(input) = input.as_mut() else { continue };
                // Anything captured before this moment is not part of the Take.
                while input.samples.pop().is_ok() {}
                take = Some((Vec::with_capacity(input_rate as usize * 300), position));
            }
            Command::StopRecording(reply) => {
                thread::sleep(Duration::from_millis(30));
                let mut finished = take.take();
                if let (Some((samples, _)), Some(input)) = (finished.as_mut(), input.as_mut()) {
                    while let Ok(sample) = input.samples.pop() {
                        samples.push(sample);
                    }
                }
                let _ = reply.send(finished.map(|(samples, backing_offset_seconds)| Take {
                    audio: Audio { samples, sample_rate: input_rate, channels: 1 },
                    backing_offset_seconds,
                }));
            }
            Command::Vocal(next) => {
                vocal = next;
                // Playing: carry on from here with the new vocal.
                let at = playback.as_ref().map(|p| f64::from_bits(p.position.load(Ordering::Relaxed)));
                let (Some(at), Some((audio, adjustments))) = (at, backing.clone()) else { continue };
                let Some(producer) = halt(&mut playback, &producer_home, shared) else { continue };
                resume_at = at;
                match start_playback(audio, output_rate, adjustments, at) {
                    Ok(stretcher) => {
                        playback = Some(spawn_feeder(
                            stretcher,
                            chain(&impulse, effects),
                            tone,
                            voice(&vocal, &impulse),
                            producer,
                            producer_back.clone(),
                            shared.clone(),
                        ))
                    }
                    Err(error) => {
                        shared.status.lock().unwrap().error = Some(format!("stretch: {error:?}"));
                        idle_producer = Some(producer);
                    }
                }
            }
            Command::SelectInput(name) => {
                if take.is_some() {
                    continue;
                }
                // The old stream closes first: some systems open a device only once.
                input = None;
                match open_input(&host, name.as_deref(), shared, &monitor_producer) {
                    Ok(opened) => input = Some(opened),
                    Err(error) => {
                        let mut status = shared.status.lock().unwrap();
                        status.input_device.clear();
                        status.input_rate = 0;
                        status.input_error = Some(error);
                    }
                }
            }
        }
    }
}

/// A stretcher over the Backing Track, at `from` seconds into it.
fn start_playback(
    audio: Arc<Audio>,
    output_rate: u32,
    adjustments: Stretch,
    from: f64,
) -> Result<Stretcher, akapela_dsp::StretchError> {
    let mut stretcher = Stretcher::new(audio, output_rate, adjustments)?;
    if from > 0.0 {
        stretcher.seek(from)?;
    }
    Ok(stretcher)
}

/// Stops the feeder, if one is running, and drops what it had queued for the
/// device. Hands back the ring's producer for the next one.
fn halt(
    playback: &mut Option<Playback>,
    producer_home: &mpsc::Receiver<rtrb::Producer<f32>>,
    shared: &Shared,
) -> Option<rtrb::Producer<f32>> {
    let p = playback.take()?;
    p.stop.store(true, Ordering::Relaxed);
    let _ = p.feeder.join();
    let producer = producer_home.recv().ok();
    shared.flush.store(true, Ordering::Relaxed);
    producer
}

/// The Effects for a new feeder, already set.
fn chain(impulse: &Arc<Impulse>, effects: Effects) -> EffectsChain {
    let mut chain = EffectsChain::new(impulse.clone(), 2);
    chain.set(effects);
    chain
}

/// The vocal for a new feeder, if one is loaded.
fn voice(vocal: &Option<Arc<PreparedVocal>>, impulse: &Arc<Impulse>) -> Option<VocalLayer> {
    vocal.as_ref().map(|vocal| VocalLayer::new(vocal.clone(), impulse.clone()))
}

fn spawn_feeder(
    stretcher: Stretcher,
    chain: EffectsChain,
    tone: Tone,
    voice: Option<VocalLayer>,
    mut producer: rtrb::Producer<f32>,
    producer_back: mpsc::Sender<rtrb::Producer<f32>>,
    shared: Arc<Shared>,
) -> Playback {
    let stop = Arc::new(AtomicBool::new(false));
    let position = Arc::new(AtomicU64::new(0f64.to_bits()));
    let (adjust, adjustments) = mpsc::channel::<Stretch>();
    let (effects, effects_changes) = mpsc::channel::<Effects>();
    let (tone_sender, tone_changes) = mpsc::channel::<Tone>();
    let (thread_stop, thread_position) = (stop.clone(), position.clone());
    let feeder = thread::Builder::new()
        .name("akapela-feeder".into())
        .spawn(move || {
            // The same block the Mix render writes (akapela_dsp::Mixer).
            let mut mixer = Mixer::new(stretcher, chain, voice);
            mixer.tone().set(tone);
            let mut seen_vocal = None;
            let mut stereo = vec![0.0f32; BLOCK_FRAMES * 2];
            let mut primed = false;
            'play: while !thread_stop.load(Ordering::Relaxed) {
                if let Some(latest) = adjustments.try_iter().last() {
                    let _ = mixer.stretcher().set(latest);
                }
                if let Some(latest) = effects_changes.try_iter().last() {
                    mixer.effects().set(latest);
                }
                if let Some(latest) = tone_changes.try_iter().last() {
                    mixer.tone().set(latest);
                }
                if let Some(layer) = mixer.vocal() {
                    shared.vocal.sync(&mut seen_vocal, layer);
                }
                if producer.slots() < BLOCK_FRAMES * 2 {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                let frames = match mixer.next(&mut stereo) {
                    Ok(frames) => frames,
                    Err(_) => break 'play,
                };
                for &sample in &stereo[..frames * 2] {
                    let _ = producer.push(sample);
                }
                thread_position.store(mixer.position_seconds().to_bits(), Ordering::Relaxed);
                // Count underruns only once the ring has filled the first time.
                if !primed && producer.slots() < BLOCK_FRAMES * 2 {
                    primed = true;
                    shared.feeding.store(true, Ordering::Relaxed);
                }
                if frames < BLOCK_FRAMES {
                    break 'play;
                }
            }
            shared.feeding.store(false, Ordering::Relaxed);
            let _ = producer_back.send(producer);
        })
        .expect("spawn feeder");
    Playback { stop, adjust, effects, tone: tone_sender, position, feeder }
}
