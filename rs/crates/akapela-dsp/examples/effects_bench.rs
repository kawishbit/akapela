//! How long the Effects take per second of 48 kHz stereo: cargo run --release --example effects_bench
use akapela_dsp::{Audio, Effects, Impulse, render_effects};

fn main() {
    let impulse = Impulse::large_hall(48_000).unwrap();
    let seconds = 20;
    let samples = (0..48_000 * seconds * 2).map(|i| ((i as f32) * 0.001).sin() * 0.3).collect();
    let source = Audio { samples, sample_rate: 48_000, channels: 2 };
    let started = std::time::Instant::now();
    let out = render_effects(&source, Effects { reverb_amount: 40, lowpass_hz: 3_000 }, impulse);
    let took = started.elapsed().as_secs_f64();
    println!(
        "{seconds} s of audio in {took:.3} s: {:.1}% of real time ({} samples)",
        took / seconds as f64 * 100.0,
        out.samples.len()
    );
}
