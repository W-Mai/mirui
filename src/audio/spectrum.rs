//! Lock-free 8-band audio spectrum bridge and reactive UI signal.

use crate::core::reactive::Signal;

/// Number of log-spaced frequency bands reported by [`AudioSpectrum`].
pub const SPECTRUM_BANDS: usize = 8;

/// Snapshot of 8-band audio energy (`0..=255` per band, bass -> treble) plus overall peak.
#[mirui::native(namespace = "mirui_audio")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioSpectrum {
    pub bands: [u8; SPECTRUM_BANDS],
    pub peak: u8,
}

impl AudioSpectrum {
    #[inline]
    pub const fn from_packed(packed: u64) -> Self {
        let bands = packed.to_le_bytes();
        let mut peak = 0u8;
        let mut i = 0usize;
        while i < SPECTRUM_BANDS {
            if bands[i] > peak {
                peak = bands[i];
            }
            i += 1;
        }
        Self { bands, peak }
    }

    #[inline]
    pub const fn to_packed(self) -> u64 {
        u64::from_le_bytes(self.bands)
    }
}

#[mirui::native]
impl AudioSpectrum {
    /// Returns the energy (`0..=255`) for frequency band `index` (`0` = sub-bass, `7` = treble).
    #[inline]
    #[native(no_panic = "index is checked against SPECTRUM_BANDS before indexing")]
    pub const fn band(&self, index: usize) -> u8 {
        if index < SPECTRUM_BANDS {
            self.bands[index]
        } else {
            0
        }
    }

    /// Returns the overall peak energy across all 8 bands (`0..=255`).
    #[inline]
    pub const fn peak(&self) -> u8 {
        self.peak
    }
}

/// Reactive 8-band audio spectrum signal published on the UI thread by `AudioPlugin`.
#[mirui::native(opaque, resource, namespace = "mirui_audio")]
#[derive(Clone)]
pub struct AudioSpectrumSignal(Signal<AudioSpectrum>);

impl Default for AudioSpectrumSignal {
    fn default() -> Self {
        Self::new(AudioSpectrum::default())
    }
}

#[mirui::native]
impl AudioSpectrumSignal {
    pub(crate) fn new(initial: AudioSpectrum) -> Self {
        Self(Signal::new(initial))
    }

    /// Read the latest 8-band audio spectrum and subscribe the active reactive owner.
    pub fn get(&self) -> AudioSpectrum {
        self.0.get()
    }

    /// Read the latest 8-band audio spectrum without creating a reactive dependency.
    pub fn get_untracked(&self) -> AudioSpectrum {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: AudioSpectrum) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}

/// Zero-allocation cross-thread 8-band spectrum handoff (`AtomicU64` on 64-bit targets,
/// dual `AtomicU32` on 32-bit atomic targets, `critical_section` on `riscv32imc`).
pub struct SpectrumBridge {
    #[cfg(target_has_atomic = "64")]
    packed: core::sync::atomic::AtomicU64,
    #[cfg(all(not(target_has_atomic = "64"), target_has_atomic = "32"))]
    lo: core::sync::atomic::AtomicU32,
    #[cfg(all(not(target_has_atomic = "64"), target_has_atomic = "32"))]
    hi: core::sync::atomic::AtomicU32,
    #[cfg(not(target_has_atomic = "32"))]
    packed: critical_section::Mutex<core::cell::Cell<u64>>,
}

impl Default for SpectrumBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumBridge {
    pub const fn new() -> Self {
        Self {
            #[cfg(target_has_atomic = "64")]
            packed: core::sync::atomic::AtomicU64::new(0),
            #[cfg(all(not(target_has_atomic = "64"), target_has_atomic = "32"))]
            lo: core::sync::atomic::AtomicU32::new(0),
            #[cfg(all(not(target_has_atomic = "64"), target_has_atomic = "32"))]
            hi: core::sync::atomic::AtomicU32::new(0),
            #[cfg(not(target_has_atomic = "32"))]
            packed: critical_section::Mutex::new(core::cell::Cell::new(0)),
        }
    }

    #[inline]
    pub fn store(&self, packed: u64) {
        #[cfg(target_has_atomic = "64")]
        self.packed
            .store(packed, core::sync::atomic::Ordering::Relaxed);
        #[cfg(all(not(target_has_atomic = "64"), target_has_atomic = "32"))]
        {
            self.lo
                .store(packed as u32, core::sync::atomic::Ordering::Relaxed);
            self.hi
                .store((packed >> 32) as u32, core::sync::atomic::Ordering::Relaxed);
        }
        #[cfg(not(target_has_atomic = "32"))]
        critical_section::with(|cs| self.packed.borrow(cs).set(packed));
    }

    #[inline]
    pub fn load(&self) -> u64 {
        #[cfg(target_has_atomic = "64")]
        {
            self.packed.load(core::sync::atomic::Ordering::Relaxed)
        }
        #[cfg(all(not(target_has_atomic = "64"), target_has_atomic = "32"))]
        {
            let lo = self.lo.load(core::sync::atomic::Ordering::Relaxed);
            let hi = self.hi.load(core::sync::atomic::Ordering::Relaxed);
            u64::from(lo) | (u64::from(hi) << 32)
        }
        #[cfg(not(target_has_atomic = "32"))]
        {
            critical_section::with(|cs| self.packed.borrow(cs).get())
        }
    }
}

/// Zero-allocation, zero-float 8-band octave energy analyzer fed directly from PCM samples.
#[derive(Clone, Debug)]
pub(crate) struct SpectrumAnalyzer {
    /// 8 cascaded one-pole lowpass states (shifts 8..=1, lowest -> highest cutoff).
    lp: [i32; SPECTRUM_BANDS],
    /// Peak energy accumulator over the current block for each of the 8 bands.
    acc: [u32; SPECTRUM_BANDS],
    /// Smoothed output levels (`0..=255`).
    smoothed: [u8; SPECTRUM_BANDS],
    block_samples: u16,
    block_size: u16,
    packed: u64,
}

impl SpectrumAnalyzer {
    pub(crate) const fn new(sample_rate: u32) -> Self {
        let raw = sample_rate / 60;
        let block = if raw < 128 {
            128
        } else if raw > 1024 {
            1024
        } else {
            raw
        } as u16;
        Self {
            lp: [0; SPECTRUM_BANDS],
            acc: [0; SPECTRUM_BANDS],
            smoothed: [0; SPECTRUM_BANDS],
            block_samples: 0,
            block_size: block,
            packed: 0,
        }
    }

    #[inline]
    pub(crate) fn push_sample(&mut self, sample: i16) -> Option<u64> {
        let x = i32::from(sample);
        // Cascade 1-pole lowpass filters from lowest cutoff (shift=8) to highest (shift=1).
        // Use symmetric zero-converging steps so `lp` always settles cleanly to `0` in silence
        // (plain arithmetic `>>` rounds toward -inf and leaves negative values stuck forever).
        let mut prev_lp = 0i32;
        for band in 0..SPECTRUM_BANDS {
            let shift = (SPECTRUM_BANDS - band) as u32;
            let state = self.lp[band];
            let diff = x - state;
            let step = if diff > 0 {
                (diff >> shift).max(1)
            } else if diff < 0 {
                -((-diff) >> shift).max(1)
            } else {
                0
            };
            let next = state + step;
            self.lp[band] = next;
            let band_val = if band == 0 {
                next.unsigned_abs()
            } else {
                (next - prev_lp).unsigned_abs()
            };
            if band_val > self.acc[band] {
                self.acc[band] = band_val;
            }
            prev_lp = next;
        }

        self.block_samples += 1;
        if self.block_samples >= self.block_size {
            self.block_samples = 0;
            for band in 0..SPECTRUM_BANDS {
                // Boost upper octave difference taps slightly for perceptually balanced bars.
                let gain_boost = 1 + (band as u32 / 3);
                let raw = ((self.acc[band].saturating_mul(gain_boost)) >> 6).min(255) as u8;
                let prev = self.smoothed[band];
                self.smoothed[band] = if raw >= prev {
                    raw
                } else {
                    prev.saturating_sub(((prev - raw) >> 2).max(4)).max(raw)
                };
                self.acc[band] = 0;
            }
            self.packed = u64::from_le_bytes(self.smoothed);
            return Some(self.packed);
        }
        None
    }

    #[inline]
    pub(crate) const fn packed(&self) -> u64 {
        self.packed
    }

    pub(crate) fn reset(&mut self) {
        self.lp = [0; SPECTRUM_BANDS];
        self.acc = [0; SPECTRUM_BANDS];
        self.smoothed = [0; SPECTRUM_BANDS];
        self.block_samples = 0;
        self.packed = 0;
    }
}
