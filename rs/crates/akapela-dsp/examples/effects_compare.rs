//! Listening test for the Effects, half one: renders the Rust reverb and
//! low-pass over a clip of a real Backing Track at each setting in `CASES`.
//! `rs/scripts/effects-listening-test.sh` runs this, then renders the same
//! clip and settings through the Nuxt app's ffmpeg filter graph.
//!
//! Usage: cargo run --release -p akapela-dsp --example effects_compare -- <in.wav> <out-dir> [seconds]

use std::path::PathBuf;

use akapela_dsp::{Audio, Effects, Impulse, render_effects, wav};

/// (reverb amount, low-pass Hz). Kept in step with effects-listening-test.sh.
const CASES: [(i32, i32); 5] = [(30, 20_000), (70, 20_000), (0, 2_000), (0, 8_000), (40, 4_000)];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, out_dir, rest @ ..] = args.as_slice() else {
        return Err("usage: effects_compare <in.wav> <out-dir> [seconds]".into());
    };
    let seconds: f64 = rest.first().map(|s| s.parse()).transpose()?.unwrap_or(30.0);
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir)?;

    let full = wav::read(input)?.to_stereo_or_mono();
    let frames = ((seconds * full.sample_rate as f64) as usize).min(full.frames());
    let clip = Audio { samples: full.samples[..frames * full.channels].to_vec(), ..full };
    wav::write_pcm16(out_dir.join("clip.wav"), &clip)?;

    let impulse = Impulse::large_hall(clip.sample_rate)?;
    for (reverb_amount, lowpass_hz) in CASES {
        let out = render_effects(&clip, Effects { reverb_amount, lowpass_hz }, impulse.clone());
        let name = format!("rust_r{reverb_amount}_lp{lowpass_hz}.wav");
        wav::write(out_dir.join(&name), &out)?;
        println!("{name}");
    }
    Ok(())
}
