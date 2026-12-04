use crate::types::Fixed;

pub type EaseFn = fn(Fixed) -> Fixed;

/// An immutable easing curve. Reuse a `static` descriptor to retain its identity across configuration updates.
#[mirui::native(opaque, ty_only)]
pub struct Easing {
    sample: EaseFn,
}

impl Easing {
    /// Declare a curve with normalized endpoints: `sample(0) == 0` and `sample(1) == 1`.
    pub const fn new(sample: EaseFn) -> Self {
        Self { sample }
    }

    pub fn sample(&self, progress: Fixed) -> Fixed {
        (self.sample)(progress)
    }
}

impl core::fmt::Debug for Easing {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Easing")
            .field(&(self as *const Self))
            .finish()
    }
}

impl PartialEq for Easing {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self, other)
    }
}

impl Eq for Easing {}

pub static LINEAR: Easing = Easing::new(linear);
pub static IN_QUAD: Easing = Easing::new(ease_in_quad);
pub static OUT_QUAD: Easing = Easing::new(ease_out_quad);
pub static IN_OUT_QUAD: Easing = Easing::new(ease_in_out_quad);
pub static IN_CUBIC: Easing = Easing::new(ease_in_cubic);
pub static OUT_CUBIC: Easing = Easing::new(ease_out_cubic);
pub static IN_OUT_CUBIC: Easing = Easing::new(ease_in_out_cubic);

pub fn linear(t: Fixed) -> Fixed {
    t
}

pub fn ease_in_quad(t: Fixed) -> Fixed {
    t * t
}

pub fn ease_out_quad(t: Fixed) -> Fixed {
    let inv = Fixed::ONE - t;
    Fixed::ONE - inv * inv
}

pub fn ease_in_out_quad(t: Fixed) -> Fixed {
    if t < Fixed::HALF {
        t * t * Fixed::from_int(2)
    } else {
        let inv = Fixed::ONE - t;
        Fixed::ONE - inv * inv * Fixed::from_int(2)
    }
}

pub fn ease_in_cubic(t: Fixed) -> Fixed {
    t * t * t
}

pub fn ease_out_cubic(t: Fixed) -> Fixed {
    let inv = Fixed::ONE - t;
    Fixed::ONE - inv * inv * inv
}

pub fn ease_in_out_cubic(t: Fixed) -> Fixed {
    if t < Fixed::HALF {
        Fixed::from_int(4) * t * t * t
    } else {
        let p = Fixed::from_int(2) * t - Fixed::from_int(2);
        Fixed::ONE + p * p * p / Fixed::from_int(2)
    }
}

pub static IN: Easing = Easing::new(ease_in_quad);
pub static OUT: Easing = Easing::new(ease_out_quad);
pub static IN_OUT: Easing = Easing::new(ease_in_out_quad);
pub static OUT_BACK: Easing = Easing::new(ease_out_back);
pub static OUT_BOUNCE: Easing = Easing::new(ease_out_bounce);

fn ease_out_back(t: Fixed) -> Fixed {
    if t == Fixed::ZERO || t == Fixed::ONE {
        return t;
    }
    let x = t - Fixed::ONE;
    Fixed::ONE + x * x * (Fixed::from_ratio(270158, 100000) * x + Fixed::from_ratio(170158, 100000))
}

fn ease_out_bounce(t: Fixed) -> Fixed {
    if t <= Fixed::ZERO || t >= Fixed::ONE {
        return t;
    }
    let (center, offset) = if t < Fixed::from_ratio(4, 11) {
        (Fixed::ZERO, Fixed::ZERO)
    } else if t < Fixed::from_ratio(8, 11) {
        (Fixed::from_ratio(6, 11), Fixed::from_ratio(3, 4))
    } else if t < Fixed::from_ratio(10, 11) {
        (Fixed::from_ratio(9, 11), Fixed::from_ratio(15, 16))
    } else {
        (Fixed::from_ratio(21, 22), Fixed::from_ratio(63, 64))
    };
    let x = t - center;
    Fixed::from_ratio(121, 16) * x * x + offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_preserve_samples_and_static_identity() {
        static CUSTOM: Easing = Easing::new(ease_out_cubic);
        for (curve, sample) in [
            (&LINEAR, linear as EaseFn),
            (&IN_QUAD, ease_in_quad),
            (&OUT_QUAD, ease_out_quad),
            (&IN_OUT_QUAD, ease_in_out_quad),
            (&IN_CUBIC, ease_in_cubic),
            (&OUT_CUBIC, ease_out_cubic),
            (&IN_OUT_CUBIC, ease_in_out_cubic),
        ] {
            assert!(curve == core::hint::black_box(curve));
            assert!(curve != &CUSTOM);
            assert_eq!(curve.sample(Fixed::ZERO), Fixed::ZERO);
            assert_eq!(curve.sample(Fixed::ONE), Fixed::ONE);
            for step in 0..=256 {
                let t = Fixed::from_ratio(step, 256);
                assert_eq!(curve.sample(t), sample(t));
            }
        }
    }
}

/// The named curves of this module, as associated constants of [`Easing`]
/// so the API description can list them (`ease::OUT` is `Easing::OUT`).
#[mirui::native(name = "Easing_presets")]
impl Easing {
    pub const LINEAR: &'static Easing = &LINEAR;
    pub const IN_QUAD: &'static Easing = &IN_QUAD;
    pub const OUT_QUAD: &'static Easing = &OUT_QUAD;
    pub const IN_OUT_QUAD: &'static Easing = &IN_OUT_QUAD;
    pub const IN_CUBIC: &'static Easing = &IN_CUBIC;
    pub const OUT_CUBIC: &'static Easing = &OUT_CUBIC;
    pub const IN_OUT_CUBIC: &'static Easing = &IN_OUT_CUBIC;
    pub const IN: &'static Easing = &IN;
    pub const OUT: &'static Easing = &OUT;
    pub const IN_OUT: &'static Easing = &IN_OUT;
    pub const OUT_BACK: &'static Easing = &OUT_BACK;
    pub const OUT_BOUNCE: &'static Easing = &OUT_BOUNCE;
}
