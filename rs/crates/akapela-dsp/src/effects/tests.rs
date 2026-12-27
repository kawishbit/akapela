use super::*;

/// A little pseudo-random noise, the same every run.
fn noise(frames: usize, channels: usize, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..frames * channels)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        })
        .collect()
}

fn sine(hz: f32, frames: usize, rate: u32) -> Audio {
    let samples = (0..frames).map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.5).collect();
    Audio { samples, sample_rate: rate, channels: 1 }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn neutral_effects_leave_the_audio_untouched() {
    let impulse = Impulse::large_hall(48_000).unwrap();
    let source = Audio { samples: noise(4_000, 2, 1), sample_rate: 48_000, channels: 2 };
    let out = render_effects(&source, Effects::NEUTRAL, impulse);
    assert_eq!(out.samples, source.samples);
}

#[test]
fn the_reverb_is_the_linear_convolution_with_the_impulse_response() {
    // Long enough for a head and several tail partitions, short enough to check directly.
    let ir = Audio { samples: noise(1_000, 1, 7), sample_rate: 44_100, channels: 1 };
    let impulse = Impulse::new(ir.clone(), 44_100).unwrap();
    let input = noise(3_000, 1, 3);
    let source = Audio { samples: input.clone(), sample_rate: 44_100, channels: 1 };
    let wet = render_effects(&source, Effects { reverb_amount: 100, lowpass_hz: LOWPASS_OFF_HZ }, impulse);
    for n in (0..input.len()).step_by(37) {
        let expected: f32 = (0..=n.min(ir.samples.len() - 1)).map(|i| ir.samples[i] * input[n - i]).sum();
        assert!((wet.samples[n] - expected).abs() < 1e-4, "sample {n}: {} vs {expected}", wet.samples[n]);
    }
}

#[test]
fn rendering_offline_is_sample_identical_to_the_live_chain() {
    let impulse = Impulse::large_hall(48_000).unwrap();
    let effects = Effects { reverb_amount: 40, lowpass_hz: 3_000 };
    let source = Audio { samples: noise(20_000, 2, 5), sample_rate: 48_000, channels: 2 };
    let offline = render_effects(&source, effects, impulse.clone());

    // Live, the engine hands the chain whatever block sizes it has.
    let mut chain = EffectsChain::new(impulse, 2);
    chain.set(effects);
    let mut live = source.samples.clone();
    let mut start = 0;
    for size in [1, 7, 128, 333, 512, 2].iter().cycle() {
        if start >= live.len() {
            break;
        }
        let end = (start + size * 2).min(live.len());
        chain.process(&mut live[start..end]);
        start = end;
    }
    assert_eq!(live, offline.samples);
}

#[test]
fn the_low_pass_keeps_the_lows_and_cuts_the_highs() {
    let impulse = Impulse::large_hall(48_000).unwrap();
    let effects = Effects { reverb_amount: REVERB_OFF, lowpass_hz: 1_000 };
    let low = render_effects(&sine(100.0, 48_000, 48_000), effects, impulse.clone());
    let high = render_effects(&sine(10_000.0, 48_000, 48_000), effects, impulse);
    let settled = 4_800..48_000;
    assert!((rms(&low.samples[settled.clone()]) / 0.3536 - 1.0).abs() < 0.02);
    // Two poles: about 40 dB down a decade above the cutoff.
    assert!(rms(&high.samples[settled]) < 0.3536 * 0.02);
}

#[test]
fn the_large_hall_is_prepared_for_the_rate_it_plays_at() {
    let at_48k = Impulse::large_hall(48_000).unwrap();
    let at_44k = Impulse::large_hall(44_100).unwrap();
    assert_eq!((at_48k.sample_rate(), at_44k.sample_rate()), (48_000, 44_100));
    assert!(at_48k.partitions() > at_44k.partitions());
}

#[test]
fn a_filter_switched_off_and_on_again_starts_from_silence() {
    let impulse = Impulse::large_hall(44_100).unwrap();
    let mut chain = EffectsChain::new(impulse.clone(), 1);
    let on = Effects { reverb_amount: 50, lowpass_hz: LOWPASS_OFF_HZ };
    chain.set(on);
    chain.process(&mut noise(10_000, 1, 9));
    chain.set(Effects::NEUTRAL);
    chain.set(on);
    let mut after = noise(2_000, 1, 11);
    chain.process(&mut after);

    let fresh = render_effects(&Audio { samples: noise(2_000, 1, 11), sample_rate: 44_100, channels: 1 }, on, impulse);
    assert_eq!(after, fresh.samples);
}
