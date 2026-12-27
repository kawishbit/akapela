//! The live side of a Take's vocal: the `VocalMix` the screen changes,
//! shared with the audio thread through atomics. The vocal itself is mixed
//! by `akapela_dsp::VocalLayer`, the same layer the Mix render runs.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use akapela_dsp::{Effects, VocalLayer, VocalMix};

/// The live `VocalMix`, shared with the audio thread: atomics only.
#[derive(Default)]
pub(crate) struct Controls {
    nudge_ms: AtomicU64,
    vocal_gain: AtomicU32,
    backing_gain: AtomicU32,
    /// Reverb amount (high half) and low-pass Hz (low half).
    effects: AtomicU64,
    /// Bumped on every change.
    version: AtomicU64,
}

impl Controls {
    pub(crate) fn new() -> Controls {
        let controls = Controls::default();
        controls.set(VocalMix::default());
        controls
    }

    pub(crate) fn set(&self, mix: VocalMix) {
        self.nudge_ms.store(mix.nudge_ms as u64, Ordering::Relaxed);
        self.vocal_gain.store(mix.vocal_gain.max(0.0).to_bits(), Ordering::Relaxed);
        self.backing_gain.store(mix.backing_gain.max(0.0).to_bits(), Ordering::Relaxed);
        self.effects.store(pack(mix.effects), Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }

    fn get(&self) -> VocalMix {
        VocalMix {
            nudge_ms: self.nudge_ms.load(Ordering::Relaxed) as i64,
            vocal_gain: f32::from_bits(self.vocal_gain.load(Ordering::Relaxed)),
            backing_gain: f32::from_bits(self.backing_gain.load(Ordering::Relaxed)),
            effects: unpack(self.effects.load(Ordering::Relaxed)),
        }
    }

    /// Hands `layer` whatever changed since `seen`, before its next block.
    pub(crate) fn sync(&self, seen: &mut Option<u64>, layer: &mut VocalLayer) {
        let version = self.version.load(Ordering::Acquire);
        if *seen != Some(version) {
            layer.set(self.get());
            *seen = Some(version);
        }
    }
}

pub(crate) fn pack(effects: Effects) -> u64 {
    ((effects.reverb_amount as u32 as u64) << 32) | effects.lowpass_hz as u32 as u64
}

pub(crate) fn unpack(bits: u64) -> Effects {
    Effects { reverb_amount: (bits >> 32) as u32 as i32, lowpass_hz: bits as u32 as i32 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use akapela_dsp::{Audio, Impulse, PreparedVocal, Vocal};

    #[test]
    fn effects_pack_and_unpack() {
        let effects = Effects { reverb_amount: 35, lowpass_hz: 4_200 };
        assert_eq!(unpack(pack(effects)), effects);
    }

    #[test]
    fn the_layer_hears_a_change_once() {
        let rate = 1_000;
        let vocal = Vocal {
            audio: Audio { samples: vec![1.0; 4], sample_rate: rate, channels: 1 },
            start_seconds: 0.0,
            tempo: 1.0,
        };
        let impulse = Impulse::new(Audio { samples: vec![1.0], sample_rate: rate, channels: 1 }, rate).unwrap();
        let mut layer = VocalLayer::new(PreparedVocal::new(vocal, rate).unwrap(), impulse);
        let controls = Controls::new();
        let mut seen = None;
        controls.set(VocalMix { vocal_gain: 0.5, ..VocalMix::default() });
        controls.sync(&mut seen, &mut layer);
        assert_eq!(layer.vocal_mix().vocal_gain, 0.5);
        let mut block = vec![0.0; 2];
        layer.mix(&mut block, 0.0);
        assert_eq!(block, [0.5, 0.5]);
    }
}
