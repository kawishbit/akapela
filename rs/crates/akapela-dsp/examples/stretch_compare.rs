//! Listening test, half one: renders the Rust stretch over a clip of a real
//! Backing Track at each setting in `CASES`. `rs/spike/listening-test.sh` runs
//! this and renders the same clip and settings through today's Rubber Band.
//!
//! Usage: cargo run --release -p akapela-dsp --example stretch_compare -- <in.wav> <out-dir> [seconds]

use std::{path::PathBuf, time::Instant};

use akapela_dsp::{Adjustments, Audio, render, wav};

/// (semitones, tempo). Kept in step with listening-test.sh.
const CASES: [(f64, f64); 5] = [(0.0, 1.0), (3.0, 1.0), (-3.0, 1.0), (0.0, 0.8), (0.0, 1.2)];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, out_dir, rest @ ..] = args.as_slice() else {
        return Err("usage: stretch_compare <in.wav> <out-dir> [seconds]".into());
    };
    let seconds: f64 = rest.first().map(|s| s.parse()).transpose()?.unwrap_or(45.0);
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir)?;

    let full = wav::read(input)?.to_stereo_or_mono();
    let frames = ((seconds * full.sample_rate as f64) as usize).min(full.frames());
    let clip = Audio { samples: full.samples[..frames * full.channels].to_vec(), ..full };
    wav::write_pcm16(out_dir.join("clip.wav"), &clip)?;

    for (semitones, tempo) in CASES {
        let started = Instant::now();
        let out = render(&clip, clip.sample_rate, Adjustments { semitones, tempo })?;
        let name = format!("rust_p{semitones:+}_t{tempo}.wav");
        wav::write(out_dir.join(&name), &out)?;
        println!(
            "{name}: {:.1}s of audio in {:.2}s ({:.0}x real time)",
            out.seconds(),
            started.elapsed().as_secs_f64(),
            out.seconds() / started.elapsed().as_secs_f64()
        );
    }
    Ok(())
}
