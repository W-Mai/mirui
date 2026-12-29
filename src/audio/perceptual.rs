//! Psychophysically linear audio volume curves based on Stevens' Power Law.
//!
//! Human loudness perception follows Stevens' power law ($L \propto I^{0.3}$,
//! equivalently $L \propto A^{0.6}$): a **10 dB** drop halves perceived loudness,
//! and a **20 dB** drop quarters it. Mapping a `0..=100` user slider linearly to
//! amplitude makes the upper half feel flat while cramming almost all audible
//! dynamics into the bottom 15%; mapping it linearly across a wide 45+ dB codec
//! register makes `50%` sound less than a quarter as loud as `100%`.
//!
//! These pure-integer `const` lookup tables require zero floating-point math,
//! zero `libm`, and zero heap allocation so every `no_std` MCU, desktop, and
//! browser target shares the same perceptual curve.

/// Linear mixer gain (`0..=255`) for perceptual loudness slider `0..=100`.
///
/// Follows $A(p) = (p / 100)^{1 / (2 \log_{10} 2)} \approx (p / 100)^{1.661}$:
/// - `100%` -> `255` (`0.0 dB`, full loudness)
/// - `50%`  -> `81` (`-9.96 dB`, half perceived loudness)
/// - `25%`  -> `26` (`-19.83 dB`, quarter perceived loudness)
/// - `0%`   -> `0` (muted)
#[rustfmt::skip]
const STEVENS_GAIN_U8_LUT: [u8; 101] = [
      0,   1,   1,   1,   1,   2,   2,   3,   4,   5,
      6,   7,   8,   9,  10,  11,  12,  13,  15,  16,
     18,  19,  21,  22,  24,  26,  27,  29,  31,  33,
     35,  36,  38,  40,  42,  45,  47,  49,  51,  53,
     56,  58,  60,  63,  65,  68,  70,  73,  75,  78,
     81,  83,  86,  89,  92,  94,  97, 100, 103, 106,
    109, 112, 115, 118, 122, 125, 128, 131, 134, 138,
    141, 144, 148, 151, 155, 158, 162, 165, 169, 172,
    176, 180, 183, 187, 191, 195, 198, 202, 206, 210,
    214, 218, 222, 226, 230, 234, 238, 242, 247, 251,
    255,
];

/// Relative attenuation in `0.5 dB` units (0 to -84, i.e., `0.0 dB` to `-42.0 dB`)
/// for a perceptual loudness slider `1..=100` using a knee-stabilized Stevens'
/// Power Law curve (`L_eff(p) = eps + (1 - eps) * (p / 100)` with `-45 dB` anchor).
///
/// Keeps `50%` at `-9.5 dB` (~exact perceived half-loudness) and `25%` at `-18.0 dB`
/// (~quarter loudness) while ensuring `1%..=10%` remains smoothly audible above
/// typical Class-D micro-speaker noise floors without deadzone clipping.
#[rustfmt::skip]
const STEVENS_REL_HALF_DB_45: [i16; 101] = [
      0, -84, -80, -76, -72, -69, -66, -63, -61, -59,
    -57, -55, -53, -51, -50, -48, -47, -45, -44, -43,
    -42, -41, -39, -38, -37, -36, -35, -35, -34, -33,
    -32, -31, -30, -30, -29, -28, -27, -27, -26, -25,
    -25, -24, -23, -23, -22, -22, -21, -20, -20, -19,
    -19, -18, -18, -17, -17, -16, -16, -15, -15, -14,
    -14, -13, -13, -13, -12, -12, -11, -11, -11, -10,
    -10,  -9,  -9,  -9,  -8,  -8,  -8,  -7,  -7,  -6,
     -6,  -6,  -5,  -5,  -5,  -4,  -4,  -4,  -4,  -3,
     -3,  -3,  -2,  -2,  -2,  -1,  -1,  -1,  -1,   0,
      0,
];

/// Map a human-perceptual volume slider (`0..=100`, clamped) onto a linear
/// `0..=255` mixer amplitude gain following Stevens' Power Law.
///
/// `0` returns `0` (silent), `50` returns `81` (~`-10 dB`, half perceived loudness),
/// and `100` returns `255` (`0 dB`, unity gain).
#[inline]
pub const fn perceptual_volume_gain(percent: u8) -> u8 {
    let idx = if percent > 100 { 100 } else { percent } as usize;
    STEVENS_GAIN_U8_LUT[idx]
}

/// Map a human-perceptual volume slider (`0..=100`, clamped) onto a hardware
/// audio codec DAC volume in `0.5 dB` register units (common `0.5 dB`/LSB I2S
/// DAC codecs).
///
/// Returns `None` when `percent == 0` so callers can engage hardware soft-mute /
/// amplifier shutdown. For `1..=100`, applies the Stevens' Power Law attenuation
/// curve anchored at `max_db_half` (at `100%`) and smoothly clamped to at least
/// `floor_db_half` (when `floor_db_half <= max_db_half`).
#[inline]
pub const fn perceptual_volume_db_half(
    percent: u8,
    floor_db_half: i16,
    max_db_half: i16,
) -> Option<i16> {
    if percent == 0 {
        return None;
    }
    let idx = if percent > 100 { 100 } else { percent } as usize;
    let floor = floor_db_half as i32;
    let max = max_db_half as i32;
    let span = max - floor;
    if span <= 0 {
        return Some(max_db_half);
    }
    // Base table spans 84 half-dB steps (42 dB); rescale cleanly in i32 when a
    // hardware codec requests a narrower or wider usable dynamic range.
    let base_att = STEVENS_REL_HALF_DB_45[idx] as i32; // -84..=0
    let scaled_att = if span == 84 {
        base_att
    } else {
        // Round to nearest integer half-dB while preserving exact 0 at 100%.
        let num = base_att * span;
        if num < 0 {
            (num - 42) / 84
        } else {
            (num + 42) / 84
        }
    };
    let val = max + scaled_att;
    let clamped = if val < floor {
        floor
    } else if val > max {
        max
    } else {
        val
    };
    Some(clamped as i16)
}

#[cfg(test)]
#[path = "../../tests/unit/audio/perceptual.rs"]
mod tests;
