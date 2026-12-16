//! Headless check of the native engine on this machine's default devices:
//! plays a Backing Track for a few seconds, shifts pitch partway through,
//! records the microphone throughout, and writes the Take.
//!
//! Usage: cargo run --release -p akapela-audio --example probe -- <backing.wav> <take-out.wav> [seconds]

use std::{thread, time::Duration};

use akapela_audio::Engine;
use akapela_dsp::{Adjustments, wav};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [backing, out, rest @ ..] = args.as_slice() else {
        return Err("usage: probe <backing.wav> <take-out.wav> [seconds]".into());
    };
    let seconds: u64 = rest.first().map(|s| s.parse()).transpose()?.unwrap_or(6);

    let engine = Engine::start();
    engine.load(wav::read(backing)?, Adjustments::default());
    thread::sleep(Duration::from_millis(300));
    engine.play();
    engine.record();
    for tick in 0..seconds * 4 {
        thread::sleep(Duration::from_millis(250));
        if tick == seconds * 2 {
            engine.adjust(Adjustments { semitones: 3.0, tempo: 1.1 });
        }
        let s = engine.status();
        if let Some(error) = s.error {
            return Err(error.into());
        }
        if tick % 4 == 0 {
            println!(
                "pos {:6.2}s  rec {:5.2}s  mic peak {:.3}  underruns {}",
                s.position_seconds, s.recorded_seconds, s.input_peak, s.underruns
            );
        }
    }
    let take = engine.stop_recording().ok_or("no take")?;
    engine.stop();
    let s = engine.status();
    println!("out: {} @ {} Hz | in: {} @ {} Hz", s.output_device, s.output_rate, s.input_device, s.input_rate);
    println!(
        "take: {:.2}s, starts at backing {:.3}s, underruns {}",
        take.audio.seconds(),
        take.backing_offset_seconds,
        s.underruns
    );
    wav::write(out, &take.audio)?;
    Ok(())
}
