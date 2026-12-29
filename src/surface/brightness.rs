//! CIE 1931 $L^*$ perceptual lightness curve for OLED, AMOLED, and PWM LCD backlights.
//!
//! Human brightness perception is strongly nonlinear: a display emitting `50%`
//! physical luminance ($Y / Y_{\max} = 0.5$) looks roughly `76%` bright ($L^* \approx 76$),
//! whereas perceived half-brightness ($L^* = 50$) corresponds to only `~18.4%`
//! physical luminance. Without psychovisual compensation, brightness sliders feel
//! jumpy at night-mode low values and barely change across the upper half.
//!
//! Exact CIE 1931 $L^* \to Y$ mapping (precomputed into a 512-byte `const` LUT;
//! zero runtime float, zero `libm`, zero allocation):
//! - $Y = L^* / 903.3$ for $L^* \le 8$
//! - $Y = ((L^* + 16) / 116)^3$ for $L^* > 8$

/// Exact 16-bit linear physical luminance (`0..=65535`) for perceptual
/// lightness `0..=255` ($L^* = 100 \cdot \text{input} / 255$).
#[rustfmt::skip]
const CIE1931_LIGHTNESS_U16_LUT: [u16; 256] = [
        0,    28,    57,    85,   114,   142,   171,   199,
      228,   256,   285,   313,   341,   370,   398,   427,
      455,   484,   512,   541,   569,   598,   627,   658,
      689,   721,   755,   789,   825,   861,   899,   937,
      977,  1018,  1060,  1103,  1147,  1192,  1239,  1287,
     1336,  1386,  1437,  1490,  1544,  1599,  1656,  1714,
     1773,  1834,  1896,  1959,  2024,  2090,  2157,  2226,
     2297,  2369,  2442,  2517,  2593,  2671,  2751,  2832,
     2914,  2999,  3085,  3172,  3261,  3352,  3444,  3538,
     3634,  3732,  3831,  3932,  4035,  4139,  4245,  4354,
     4464,  4575,  4689,  4804,  4922,  5041,  5162,  5285,
     5410,  5537,  5666,  5797,  5930,  6065,  6202,  6341,
     6482,  6626,  6771,  6918,  7068,  7220,  7373,  7529,
     7687,  7848,  8010,  8175,  8342,  8512,  8683,  8857,
     9033,  9212,  9393,  9576,  9762,  9949, 10140, 10333,
    10528, 10725, 10926, 11128, 11333, 11541, 11751, 11963,
    12179, 12396, 12617, 12840, 13065, 13293, 13524, 13757,
    13993, 14232, 14474, 14718, 14965, 15215, 15467, 15722,
    15980, 16241, 16505, 16771, 17041, 17313, 17588, 17866,
    18147, 18431, 18717, 19007, 19300, 19596, 19894, 20196,
    20501, 20809, 21119, 21433, 21750, 22071, 22394, 22720,
    23050, 23383, 23719, 24058, 24400, 24746, 25095, 25447,
    25802, 26161, 26523, 26888, 27257, 27629, 28004, 28383,
    28765, 29151, 29540, 29932, 30328, 30728, 31131, 31537,
    31947, 32360, 32777, 33198, 33622, 34050, 34481, 34916,
    35355, 35797, 36243, 36693, 37146, 37603, 38064, 38529,
    38997, 39469, 39945, 40425, 40908, 41396, 41887, 42382,
    42881, 43384, 43891, 44401, 44916, 45435, 45957, 46484,
    47015, 47549, 48088, 48631, 49178, 49728, 50283, 50843,
    51406, 51973, 52545, 53120, 53700, 54284, 54873, 55465,
    56062, 56663, 57269, 57878, 58492, 59111, 59733, 60360,
    60992, 61627, 62268, 62912, 63561, 64215, 64873, 65535,
];

/// Map a perceptual brightness level (`0..=255`) to 16-bit linear luminance
/// (`0..=65535`) using the CIE 1931 $L^*$ lightness curve.
#[inline]
pub const fn cie1931_lightness_to_u16(perceptual: u8) -> u16 {
    CIE1931_LIGHTNESS_U16_LUT[perceptual as usize]
}

/// Map a perceptual brightness level (`0..=255`) to a linear PWM duty cycle
/// (`0..=max_duty`) using the CIE 1931 $L^*$ lightness curve.
#[inline]
pub const fn cie1931_lightness_to_duty(perceptual: u8, max_duty: u16) -> u16 {
    if perceptual == 0 || max_duty == 0 {
        return 0;
    }
    let y = CIE1931_LIGHTNESS_U16_LUT[perceptual as usize] as u32;
    let duty = ((y * (max_duty as u32) + 32_767) / 65_535) as u16;
    if duty == 0 { 1 } else { duty }
}

/// Map a perceptual brightness level (`0..=255`) to an 8-bit linear panel
/// brightness register (`0..=255`, e.g., MIPI DCS `0x51 WRDISBV`).
///
/// `0` returns `0`, `128` (`50%`) returns `~47` (`18.4%` physical luminance =
/// perceived half-brightness), and `255` returns `255`.
#[inline]
pub const fn cie1931_lightness_to_u8(perceptual: u8) -> u8 {
    cie1931_lightness_to_duty(perceptual, 255) as u8
}

/// Map a perceptual brightness level (`0..=255`) to an 8-bit linear panel
/// brightness register with an explicit minimum lit floor `min_nonzero`
/// (preserving `0 => 0` for display off, and rescaling `1..=255` smoothly
/// across `min_nonzero..=255`).
#[inline]
pub const fn cie1931_lightness_to_u8_clamped(perceptual: u8, min_nonzero: u8) -> u8 {
    if perceptual == 0 {
        return 0;
    }
    if min_nonzero == 0 {
        return cie1931_lightness_to_u8(perceptual);
    }
    let span = 255u32 - (min_nonzero as u32);
    let y = CIE1931_LIGHTNESS_U16_LUT[perceptual as usize] as u32;
    (min_nonzero as u32 + (y * span + 32_767) / 65_535) as u8
}

/// Pure-integer, `#![no_std]` perceptual lightness ($L^*$) ease-out transition
/// ramp for smooth OLED, AMOLED, and PWM LCD brightness changes.
///
/// Interpolates in CIE 1931 $L^*$ perceptual space (`0..=255`) with a cubic
/// ease-out curve (`1 - (1 - t)^3`), then callers map each stepped lightness
/// value through [`cie1931_lightness_to_u8_clamped`] or
/// [`cie1931_lightness_to_duty`]. Zero floating point and zero heap allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrightnessRamp {
    start_l: u8,
    current_l: u8,
    target_l: u8,
    start_ms: u64,
    base_duration_ms: u32,
    active_duration_ms: u32,
    active: bool,
}

impl BrightnessRamp {
    /// Default perceptual brightness transition duration (`220 ms`).
    pub const DEFAULT_DURATION_MS: u32 = 220;

    /// Create a settled ramp at `initial_l` (`0..=255`) with base transition
    /// duration `duration_ms`.
    #[inline]
    pub const fn new(initial_l: u8, duration_ms: u32) -> Self {
        Self {
            start_l: initial_l,
            current_l: initial_l,
            target_l: initial_l,
            start_ms: 0,
            base_duration_ms: duration_ms,
            active_duration_ms: 0,
            active: false,
        }
    }

    /// Current perceptual lightness (`0..=255`).
    #[inline]
    pub const fn current(&self) -> u8 {
        self.current_l
    }

    /// Target perceptual lightness (`0..=255`).
    #[inline]
    pub const fn target(&self) -> u8 {
        self.target_l
    }

    /// Whether a brightness transition is currently running.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Immediately snap current and target lightness without animation.
    #[inline]
    pub fn snap(&mut self, level_l: u8) {
        self.start_l = level_l;
        self.current_l = level_l;
        self.target_l = level_l;
        self.active_duration_ms = 0;
        self.active = false;
    }

    /// Smoothly retarget from the current perceptual lightness toward `target_l`
    /// using an adaptive duration proportional to the lightness delta.
    pub fn set_target(&mut self, target_l: u8, now_ms: u64) {
        let dur = self.adaptive_duration_ms(self.current_l.abs_diff(target_l));
        self.set_target_with_duration(target_l, now_ms, dur);
    }

    /// Smoothly retarget from the current perceptual lightness toward `target_l`
    /// over an explicit `duration_ms` (`0` snaps immediately).
    pub fn set_target_with_duration(&mut self, target_l: u8, now_ms: u64, duration_ms: u32) {
        if target_l == self.target_l && (self.active || self.current_l == target_l) {
            return;
        }
        if target_l == self.current_l || duration_ms == 0 {
            self.snap(target_l);
            return;
        }
        self.start_l = self.current_l;
        self.target_l = target_l;
        self.start_ms = now_ms;
        self.active_duration_ms = duration_ms;
        self.active = true;
    }

    /// Advance the transition to `now_ms`. Returns `Some(new_perceptual_l)`
    /// whenever the stepped perceptual lightness changed.
    pub fn advance(&mut self, now_ms: u64) -> Option<u8> {
        if !self.active {
            return None;
        }
        let elapsed = now_ms.saturating_sub(self.start_ms);
        let dur = u64::from(self.active_duration_ms);
        let next = if dur == 0 || elapsed >= dur {
            self.active = false;
            self.target_l
        } else {
            // Cubic ease-out in Q10 fixed point: `1 - (1 - t)^3`.
            // `elapsed < dur <= u32::MAX`, so `elapsed * 1024` and `inv^3 <= 2^30` never overflow.
            let t_q10 = ((elapsed * 1024) / dur).min(1024);
            let inv = 1024 - t_q10;
            let inv_cubed_q10 = (inv * inv * inv) >> 20;
            let eased_q10 = 1024 - inv_cubed_q10;
            let s = i32::from(self.start_l);
            let d = i32::from(self.target_l) - s;
            let delta = if d >= 0 {
                ((i64::from(d) * eased_q10 as i64 + 512) / 1024) as i32
            } else {
                ((i64::from(d) * eased_q10 as i64 - 512) / 1024) as i32
            };
            (s + delta).clamp(0, 255) as u8
        };
        if next != self.current_l {
            self.current_l = next;
            Some(next)
        } else {
            None
        }
    }

    const fn adaptive_duration_ms(&self, delta: u8) -> u32 {
        if self.base_duration_ms == 0 || delta <= 2 {
            return 0;
        }
        let d = delta as u32;
        if d >= 96 {
            return self.base_duration_ms;
        }
        let min_dur = if self.base_duration_ms < 50 {
            self.base_duration_ms
        } else {
            50
        };
        let scaled = (self.base_duration_ms as u64 * d as u64 / 96) as u32;
        if scaled < min_dur { min_dur } else { scaled }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/brightness.rs"]
mod tests;
