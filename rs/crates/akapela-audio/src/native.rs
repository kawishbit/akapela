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

use akapela_dsp::{Audio, Effects, EffectsChain, Impulse, Stretch, Stretcher};

use crate::{Status, Take};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// About 170 ms at 48 kHz stereo: enough slack for the feeder's FFT bursts.
const OUTPUT_RING_SAMPLES: usize = 16_384;
const INPUT_RING_SAMPLES: usize = 96_000;

enum Command {
    Load(Arc<Audio>, Stretch),
    Play,
    Pause,
    Stop,
    Seek(f64),
    Adjust(Stretch),
    Effects(Effects),
    Record,
    StopRecording(mpsc::Sender<Option<Take>>),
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
    /// Ends the Take. Blocks briefly while the last buffered samples arrive.
    pub fn stop_recording(&self) -> Option<Take> {
        let (reply, response) = mpsc::channel();
        self.commands.send(Command::StopRecording(reply)).ok()?;
        response.recv_timeout(Duration::from_secs(2)).ok().flatten()
    }

    pub fn status(&self) -> Status {
        let mut status = self.shared.status.lock().unwrap().clone();
        status.input_peak = f32::from_bits(self.shared.input_peak.swap(0, Ordering::Relaxed));
        status.underruns = self.shared.underruns.load(Ordering::Relaxed);
        status
    }
}

/// State the feeder thread owns while a Backing Track plays.
struct Playback {
    stop: Arc<AtomicBool>,
    adjust: mpsc::Sender<Stretch>,
    effects: mpsc::Sender<Effects>,
    /// Source position in seconds, as f64 bits.
    position: Arc<AtomicU64>,
    feeder: thread::JoinHandle<()>,
}

fn run(commands: mpsc::Receiver<Command>, shared: &Arc<Shared>) -> Result<(), String> {
    let host = cpal::default_host();
    let output = host.default_output_device().ok_or("no output device")?;
    let input = host.default_input_device().ok_or("no input device (microphone)")?;
    let output_config = output.default_output_config().map_err(|e| e.to_string())?;
    let input_config = input.default_input_config().map_err(|e| e.to_string())?;
    let output_rate = output_config.sample_rate();
    let output_channels = output_config.channels() as usize;
    let input_rate = input_config.sample_rate();
    let input_channels = input_config.channels() as usize;

    {
        let mut status = shared.status.lock().unwrap();
        status.output_device = output.description().map(|d| d.to_string()).unwrap_or_default();
        status.input_device = input.description().map(|d| d.to_string()).unwrap_or_default();
        status.output_rate = output_rate;
        status.input_rate = input_rate;
    }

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
                let mut short = false;
                for frame in data.chunks_mut(output_channels) {
                    let (l, r) = match (out_consumer.pop(), out_consumer.pop()) {
                        (Ok(l), Ok(r)) => (l, r),
                        _ => {
                            short = true;
                            (0.0, 0.0)
                        }
                    };
                    for (ch, sample) in frame.iter_mut().enumerate() {
                        *sample = gain * if ch % 2 == 0 { l } else { r };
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

    // Input: the callback keeps channel 0 only and tracks the peak.
    let (mut in_producer, mut in_consumer) = rtrb::RingBuffer::<f32>::new(INPUT_RING_SAMPLES);
    let in_shared = shared.clone();
    let input_stream = input
        .build_input_stream::<f32, _, _>(
            input_config.config(),
            move |data: &[f32], _| {
                let mut peak = 0.0f32;
                for frame in data.chunks(input_channels) {
                    peak = peak.max(frame[0].abs());
                    let _ = in_producer.push(frame[0]);
                }
                in_shared.input_peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
            },
            |e| eprintln!("input stream: {e}"),
            None,
        )
        .map_err(|e| format!("input stream: {e}"))?;
    input_stream.play().map_err(|e| e.to_string())?;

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
    let mut playback: Option<Playback> = None;
    // Where the next `Play` starts, in source seconds.
    let mut resume_at = 0.0f64;
    let mut take: Option<(Vec<f32>, f64)> = None;

    loop {
        // Drain the microphone every tick, keeping samples only while recording.
        while let Ok(sample) = in_consumer.pop() {
            if let Some((samples, _)) = take.as_mut() {
                samples.push(sample);
            }
        }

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
            status.recorded_seconds = take.as_ref().map_or(0.0, |(s, _)| s.len() as f64 / input_rate as f64);
        }

        let command = match commands.recv_timeout(Duration::from_millis(10)) {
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
            Command::Record => {
                // Anything captured before this moment is not part of the Take.
                while in_consumer.pop().is_ok() {}
                take = Some((Vec::with_capacity(input_rate as usize * 300), position));
            }
            Command::StopRecording(reply) => {
                thread::sleep(Duration::from_millis(30));
                let mut finished = take.take();
                if let Some((samples, _)) = finished.as_mut() {
                    while let Ok(sample) = in_consumer.pop() {
                        samples.push(sample);
                    }
                }
                let _ = reply.send(finished.map(|(samples, backing_offset_seconds)| Take {
                    audio: Audio { samples, sample_rate: input_rate, channels: 1 },
                    backing_offset_seconds,
                }));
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

fn spawn_feeder(
    mut stretcher: Stretcher,
    mut chain: EffectsChain,
    mut producer: rtrb::Producer<f32>,
    producer_back: mpsc::Sender<rtrb::Producer<f32>>,
    shared: Arc<Shared>,
) -> Playback {
    let stop = Arc::new(AtomicBool::new(false));
    let position = Arc::new(AtomicU64::new(0f64.to_bits()));
    let (adjust, adjustments) = mpsc::channel::<Stretch>();
    let (effects, effects_changes) = mpsc::channel::<Effects>();
    let (thread_stop, thread_position) = (stop.clone(), position.clone());
    let feeder = thread::Builder::new()
        .name("akapela-feeder".into())
        .spawn(move || {
            let channels = stretcher.channels();
            let mut block = vec![0.0f32; 512 * channels];
            let mut stereo = Vec::with_capacity(512 * 2);
            let mut primed = false;
            'play: while !thread_stop.load(Ordering::Relaxed) {
                if let Some(latest) = adjustments.try_iter().last() {
                    let _ = stretcher.set(latest);
                }
                if let Some(latest) = effects_changes.try_iter().last() {
                    chain.set(latest);
                }
                if producer.slots() < 512 * 2 {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                let frames = match stretcher.pull(&mut block) {
                    Ok(frames) => frames,
                    Err(_) => break 'play,
                };
                stereo.clear();
                for frame in block[..frames * channels].chunks(channels) {
                    stereo.extend_from_slice(&[frame[0], frame[channels - 1]]);
                }
                chain.process(&mut stereo);
                for &sample in &stereo {
                    let _ = producer.push(sample);
                }
                thread_position.store(stretcher.position_seconds().to_bits(), Ordering::Relaxed);
                // Count underruns only once the ring has filled the first time.
                if !primed && producer.slots() < 512 * 2 {
                    primed = true;
                    shared.feeding.store(true, Ordering::Relaxed);
                }
                if frames < 512 {
                    break 'play;
                }
            }
            shared.feeding.store(false, Ordering::Relaxed);
            let _ = producer_back.send(producer);
        })
        .expect("spawn feeder");
    Playback { stop, adjust, effects, position, feeder }
}
