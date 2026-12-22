use core::fmt;
use core::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

/// 24.8 fixed-point number.
/// High 24 bits = integer part, low 8 bits = fractional part.
///
/// The storage representation is private. Construct values through semantic
/// integer, floating-point, or ratio APIs instead of coupling application code
/// to the fractional-bit layout.
///
/// ```compile_fail
/// use mirui::types::Fixed;
/// let value = Fixed(128);
/// ```
///
/// ```compile_fail
/// use mirui::types::Fixed;
/// let value = Fixed::from_raw(128);
/// ```
///
/// ```compile_fail
/// use mirui::types::Fixed;
/// let value = Fixed::ONE.raw();
/// ```
///
/// ```compile_fail
/// use mirui::types::Fixed;
/// let value = Fixed::ONE.0;
/// ```
#[mirui::native(scalar)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Fixed(i32);

const FRAC_BITS: i32 = 8;
const SCALE: i32 = 1 << FRAC_BITS; // 256

#[mirui::native]
impl Fixed {
    pub const ZERO: Self = Self(0);
    pub const HALF: Self = Self(SCALE / 2);
    pub const ONE: Self = Self(SCALE);
    pub const MAX: Self = Self(i32::MAX);
    pub const MIN: Self = Self(i32::MIN);
    pub const PI: Self = Self(804); // round(π * 256) = 804, error ≈ 0.001

    #[inline(always)]
    pub const fn from_bits(bits: i32) -> Self {
        Self(bits)
    }

    #[inline(always)]
    pub const fn to_bits(self) -> i32 {
        self.0
    }

    #[inline(always)]
    pub const fn from_int(v: i32) -> Self {
        Self(v << FRAC_BITS)
    }

    /// `numerator / denominator` with Q24.8 truncation toward zero, or `None`
    /// when `denominator` is zero or the result exceeds Q24.8.
    #[inline]
    #[native(no_panic = "the denominator is checked non-zero first")]
    pub const fn checked_ratio(numerator: i32, denominator: i32) -> Option<Self> {
        if denominator == 0 {
            return None;
        }
        let raw = (numerator as i64 * SCALE as i64) / denominator as i64;
        if raw >= i32::MIN as i64 && raw <= i32::MAX as i64 {
            Some(Self(raw as i32))
        } else {
            None
        }
    }

    /// Constructs `numerator / denominator` with Q24.8 truncation toward zero.
    ///
    /// # Panics
    ///
    /// Panics when `denominator` is zero or the scaled result exceeds Q24.8.
    #[inline]
    #[native(check = "denominator != 0", trap = DivideByZero)]
    #[native(check = "Fixed::checked_ratio(numerator, denominator).is_some()", trap = OutOfBounds)]
    pub const fn from_ratio(numerator: i32, denominator: i32) -> Self {
        assert!(denominator != 0, "fixed-point denominator must not be zero");
        let raw = (numerator as i64 * SCALE as i64) / denominator as i64;
        assert!(
            raw >= i32::MIN as i64 && raw <= i32::MAX as i64,
            "fixed-point ratio is out of range"
        );
        Self(raw as i32)
    }

    #[inline(always)]
    pub const fn to_int(self) -> i32 {
        self.0 >> FRAC_BITS
    }

    #[inline(always)]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    #[inline(always)]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// Truncate toward zero, unlike [`Self::to_int`] which floors negative values. Subtracting the result leaves a fractional residue with the original sign.
    #[inline]
    #[native(check = "self.0 != i32::MIN", trap = Overflow)]
    pub const fn trunc_to_int(self) -> i32 {
        if self.0 >= 0 {
            self.0 >> FRAC_BITS
        } else {
            -((-self.0) >> FRAC_BITS)
        }
    }

    /// Round to nearest integer, returning Fixed
    #[inline(always)]
    #[native(check = "self.0 <= i32::MAX - (SCALE >> 1)", trap = Overflow)]
    pub const fn round(self) -> Self {
        Self((self.0 + (SCALE >> 1)) & !(SCALE - 1))
    }

    /// Round up (ceiling), returning Fixed
    #[inline(always)]
    #[native(check = "self.0 <= i32::MAX - (SCALE - 1)", trap = Overflow)]
    pub const fn ceil(self) -> Self {
        Self((self.0 + (SCALE - 1)) & !(SCALE - 1))
    }

    /// Round down (floor), returning Fixed
    #[inline(always)]
    pub const fn floor(self) -> Self {
        Self(self.0 & !(SCALE - 1))
    }

    #[inline]
    pub const fn from_f32(v: f32) -> Self {
        Self((v * SCALE as f32) as i32)
    }

    #[inline]
    #[native(no_panic = "float division")]
    pub const fn to_f32(self) -> f32 {
        self.0 as f32 / SCALE as f32
    }

    /// Absolute value, matching `i32::abs`: panics on [`Self::MIN`] in debug
    /// builds, wraps in release builds, and traps with overflow in dynamic
    /// modules.
    #[inline]
    #[native(check = "self.0 != i32::MIN", trap = Overflow)]
    pub const fn abs(self) -> Self {
        if self.0 < 0 { Self(-self.0) } else { self }
    }

    #[inline(always)]
    pub const fn is_integer(self) -> bool {
        self.0 & (SCALE - 1) == 0
    }

    #[inline(always)]
    pub const fn fract(self) -> Self {
        Self(self.0 & (SCALE - 1))
    }

    #[native(check = "from.0 != from.1", trap = DivideByZero)]
    #[native(check = "map_range_fits(self, from, to)", trap = Overflow)]
    pub fn map_range(
        self,
        from: (impl Into<Self>, impl Into<Self>),
        to: (impl Into<Self>, impl Into<Self>),
    ) -> Self {
        let (from_min, from_max) = (from.0.into(), from.1.into());
        let (to_min, to_max) = (to.0.into(), to.1.into());
        let t = (self - from_min) / (from_max - from_min);
        to_min + t * (to_max - to_min)
    }

    /// Map from [0..ONE] to [0..to]
    pub fn map01(self, to: impl Into<Self>) -> Self {
        self * to.into()
    }

    /// Square root. For Fixed value v = raw/256, result is sqrt(v) in Fixed.
    /// Algebra: sqrt(raw/256) = sqrt(raw)/16 → as raw, we need sqrt(raw << 8).
    /// Use u64 for the shifted value to avoid overflow at raw > i32::MAX >> 8.
    pub fn sqrt(self) -> Self {
        if self.0 <= 0 {
            return Self::ZERO;
        }
        let n = (self.0 as u64) << FRAC_BITS;
        Self(n.isqrt() as i32)
    }

    /// Fast inverse square root: `1 / sqrt(self)`.
    /// Uses `sqrt()` then division. For animation tick (~1 call/frame)
    /// this is fast enough; avoids tuning magic numbers.
    #[native(no_panic = "the divisor is checked non-zero first")]
    pub fn rsqrt(self) -> Self {
        if self.0 <= 0 {
            return Self::MAX;
        }
        let s = self.sqrt();
        if s.0 == 0 {
            return Self::MAX;
        }
        Self::ONE / s
    }

    #[native(no_panic = "constant divisors")]
    pub fn sin_deg(angle_deg: Self) -> Self {
        let turn = Self::from_int(360);
        let reduced = Self(angle_deg.0.rem_euclid(turn.0));
        let rad = reduced * Self::PI / Self::from_int(180);
        sin_rad(rad)
    }

    #[native(no_panic = "constant divisors")]
    pub fn cos_deg(angle_deg: Self) -> Self {
        let turn = Self::from_int(360);
        let reduced = angle_deg.0.rem_euclid(turn.0);
        Self::sin_deg(Self(Self::from_int(90).0.wrapping_sub(reduced)))
    }

    pub fn sin_rad(angle_rad: Self) -> Self {
        sin_rad(angle_rad)
    }

    #[native(no_panic = "constant divisors")]
    pub fn cos_rad(angle_rad: Self) -> Self {
        let two_pi = Self::PI * 2;
        let reduced = angle_rad.0.rem_euclid(two_pi.0);
        sin_rad(Self((Self::PI / Self::from_int(2)).0.wrapping_sub(reduced)))
    }

    #[native(no_panic = "constant divisor")]
    pub fn golden_ratio_conjugate() -> Self {
        Self::from_int(2) / (Self::ONE + Self::from_int(5).sqrt())
    }

    /// Two-argument arctangent — angle (in radians) of the vector
    /// `(x, y)`, in `(-π, π]`. Pure integer math, no FP fallback.
    #[native(check = "y.0 != i32::MIN && x.0 != i32::MIN", trap = Overflow)]
    pub fn atan2(y: Self, x: Self) -> Self {
        atan2_rad(y, x)
    }
}

/// Whether [`Fixed::map_range`] stays within Q24.8 for these arguments.
fn map_range_fits(
    value: Fixed,
    from: (impl Into<Fixed>, impl Into<Fixed>),
    to: (impl Into<Fixed>, impl Into<Fixed>),
) -> bool {
    let (from_min, from_max): (Fixed, Fixed) = (from.0.into(), from.1.into());
    let (to_min, to_max): (Fixed, Fixed) = (to.0.into(), to.1.into());
    let (Some(offset), Some(span), Some(range)) = (
        value.0.checked_sub(from_min.0),
        from_max.0.checked_sub(from_min.0),
        to_max.0.checked_sub(to_min.0),
    ) else {
        return false;
    };
    if span == 0 {
        return true;
    }
    let t = Fixed(offset) / Fixed(span);
    to_min.0.checked_add((t * Fixed(range)).0).is_some()
}

fn sin_rad(x: Fixed) -> Fixed {
    let two_pi = Fixed::PI * 2;
    let a = Fixed(x.0.rem_euclid(two_pi.0));

    let half_pi = Fixed::PI / 2;
    let (mut a, sign) = if a < half_pi {
        (a, 1)
    } else if a < Fixed::PI {
        (Fixed::PI - a, 1)
    } else if a < half_pi * 3 {
        (a - Fixed::PI, -1)
    } else {
        (two_pi - a, -1)
    };

    let quarter_pi = Fixed::PI / 4;
    let use_cos = a > quarter_pi;
    if use_cos {
        a = half_pi - a;
    }

    // Taylor: sin(x) = x - x³/6 + x⁵/120 - x⁷/5040 + ...
    //         cos(x) = 1 - x²/2 + x⁴/24 - x⁶/720 + ...
    let x2 = a * a;
    let result = if use_cos {
        let x4 = x2 * x2;
        let x6 = x4 * x2;
        Fixed::ONE - x2 / 2 + x4 / 24 - x6 / 720
    } else {
        let x3 = a * x2;
        let x5 = x3 * x2;
        let x7 = x5 * x2;
        a - x3 / 6 + x5 / 120 - x7 / 5040
    };

    if sign < 0 { -result } else { result }
}

/// atan2 in radians, output in (-π, π].
///
/// Quadrant-fold to z = min(|y|,|x|)/max ∈ [0,1], then map any z>tan(π/8)
/// through the half-angle identity atan(z)=π/4+atan((z-1)/(z+1)). The
/// shifted argument lives in [-tan(π/8), 0], where the Maclaurin series
/// `z - z³/3 + z⁵/5` is already <1 LSB at the Q24.8 scale; without the
/// shift the series at z=1 leaves ~0.09 rad of error, larger than the
/// downstream Pinch / Rotate threshold.
fn atan2_rad(y: Fixed, x: Fixed) -> Fixed {
    let zero = Fixed::ZERO;
    let pi = Fixed::PI;
    let half_pi = pi / 2;
    let quarter_pi = pi / 4;

    if x == zero && y == zero {
        return zero;
    }

    let ax = x.abs();
    let ay = y.abs();

    // z = ay/ax in [0,1] when |y|<=|x|; swap branch tracks the
    // "atan(1/z)+π/2" identity for the other half.
    let (z, swap) = if ay <= ax {
        (ay / ax.max(Fixed::from_ratio(1, 256)), false)
    } else {
        (ax / ay.max(Fixed::from_ratio(1, 256)), true)
    };

    // tan(π/8) ≈ 0.4142136 → 0.4142136 * 256 = 106.04
    let tan_pi_8 = Fixed::from_ratio(106, 256);
    let (zp, offset) = if z > tan_pi_8 {
        ((z - Fixed::ONE) / (z + Fixed::ONE), quarter_pi)
    } else {
        (z, zero)
    };

    let zp2 = zp * zp;
    let zp3 = zp * zp2;
    let zp5 = zp3 * zp2;
    let mut a = offset + zp - zp3 / Fixed::from_int(3) + zp5 / Fixed::from_int(5);

    if swap {
        a = half_pi - a;
    }

    let sx = x.0 >= 0;
    let sy = y.0 >= 0;
    match (sx, sy) {
        (true, true) => a,
        (true, false) => -a,
        (false, true) => pi - a,
        (false, false) => -(pi - a),
    }
}

#[mirui::native]
impl Add for Fixed {
    type Output = Self;
    #[inline(always)]
    #[native(check = "self.0.checked_add(rhs.0).is_some()", trap = Overflow)]
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

#[mirui::native]
impl AddAssign for Fixed {
    #[inline(always)]
    #[native(check = "self.0.checked_add(rhs.0).is_some()", trap = Overflow)]
    fn add_assign(&mut self, rhs: Self) {
        self.0 += rhs.0;
    }
}

#[mirui::native]
impl Sub for Fixed {
    type Output = Self;
    #[inline(always)]
    #[native(check = "self.0.checked_sub(rhs.0).is_some()", trap = Overflow)]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

#[mirui::native]
impl SubAssign for Fixed {
    #[inline(always)]
    #[native(check = "self.0.checked_sub(rhs.0).is_some()", trap = Overflow)]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 -= rhs.0;
    }
}

#[mirui::native]
impl Mul for Fixed {
    type Output = Self;
    #[inline(always)]
    fn mul(self, rhs: Self) -> Self {
        // Keep the full product until rescaling, including for representable results.
        Self(((i64::from(self.0) * i64::from(rhs.0)) >> FRAC_BITS) as i32)
    }
}

#[mirui::native]
impl Div for Fixed {
    type Output = Self;
    #[inline]
    #[native(check = "rhs.0 != 0", trap = DivideByZero)]
    fn div(self, rhs: Self) -> Self {
        // Native 32-bit CPUs otherwise need a software i64 quotient.
        #[cfg(all(target_pointer_width = "32", not(target_family = "wasm")))]
        if let Some(quotient) = native_fixed_quotient(self.0, rhs.0) {
            return Self(quotient);
        }
        // Preserve wide numerators and the MIN / -1 narrowing case.
        Self((((self.0 as i64) << FRAC_BITS) / (rhs.0 as i64)) as i32)
    }
}

#[cfg(any(test, all(target_pointer_width = "32", not(target_family = "wasm"))))]
#[inline]
fn native_fixed_quotient(numerator: i32, denominator: i32) -> Option<i32> {
    numerator.checked_mul(SCALE)?.checked_div(denominator)
}

#[mirui::native]
impl Neg for Fixed {
    type Output = Self;
    #[inline(always)]
    #[native(check = "self.0.checked_neg().is_some()", trap = Overflow)]
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

#[mirui::native(name = "Mul_i32_for_Fixed")]
impl Mul<i32> for Fixed {
    type Output = Self;
    #[inline(always)]
    #[native(check = "self.0.checked_mul(rhs).is_some()", trap = Overflow)]
    fn mul(self, rhs: i32) -> Self {
        Self(self.0 * rhs)
    }
}

#[mirui::native(name = "Div_i32_for_Fixed")]
impl Div<i32> for Fixed {
    type Output = Self;
    #[inline]
    #[native(check = "rhs != 0", trap = DivideByZero)]
    #[native(check = "self.0 != i32::MIN || rhs != -1", trap = Overflow)]
    fn div(self, rhs: i32) -> Self {
        Self(self.0 / rhs)
    }
}

#[mirui::native]
impl From<i32> for Fixed {
    #[inline(always)]
    fn from(v: i32) -> Self {
        Self::from_int(v)
    }
}

#[mirui::native]
impl From<u16> for Fixed {
    #[inline(always)]
    fn from(v: u16) -> Self {
        Self::from_int(v as i32)
    }
}

#[mirui::native]
impl From<u32> for Fixed {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self::from_int(v as i32)
    }
}

#[mirui::native]
impl From<f32> for Fixed {
    #[inline]
    fn from(v: f32) -> Self {
        Self::from_f32(v)
    }
}

#[mirui::native]
impl PartialEq<i32> for Fixed {
    #[inline]
    fn eq(&self, other: &i32) -> bool {
        (self.0 as i64) == ((*other as i64) << FRAC_BITS)
    }
}

#[mirui::native]
impl PartialEq<Fixed> for i32 {
    #[inline]
    fn eq(&self, other: &Fixed) -> bool {
        ((*self as i64) << FRAC_BITS) == (other.0 as i64)
    }
}

#[mirui::native]
impl PartialOrd<i32> for Fixed {
    #[inline]
    fn partial_cmp(&self, other: &i32) -> Option<core::cmp::Ordering> {
        Some((self.0 as i64).cmp(&((*other as i64) << FRAC_BITS)))
    }
}

#[mirui::native]
impl PartialOrd<Fixed> for i32 {
    #[inline]
    fn partial_cmp(&self, other: &Fixed) -> Option<core::cmp::Ordering> {
        Some(((*self as i64) << FRAC_BITS).cmp(&(other.0 as i64)))
    }
}

#[mirui::native]
impl fmt::Debug for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fixed({})", self.to_f32())
    }
}

/// Q48.16 fixed-point (i64 raw, 16 fractional bits). Used for intermediate
/// values that need more precision or range than [`Fixed`] can provide —
/// e.g. 3×3 homography matrix elements, distance-squared in quad rasterization.
///
/// ```compile_fail
/// use mirui::types::Fixed64;
/// let value = Fixed64(65_536);
/// ```
///
/// ```compile_fail
/// use mirui::types::Fixed64;
/// let value = Fixed64::from_raw(65_536);
/// ```
///
/// ```compile_fail
/// use mirui::types::Fixed64;
/// let value = Fixed64::ONE.raw();
/// ```
#[mirui::native]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(transparent)]
pub struct Fixed64(i64);

const FRAC_BITS_64: i64 = 16;
const SCALE_64: i64 = 1 << FRAC_BITS_64;

#[mirui::native]
impl Fixed64 {
    /// Construct from the raw Q48.16 representation.
    pub const fn from_bits(bits: i64) -> Self {
        Self(bits)
    }

    /// Return the raw Q48.16 representation.
    pub const fn to_bits(self) -> i64 {
        self.0
    }

    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(SCALE_64);

    #[inline]
    pub const fn from_int(v: i64) -> Self {
        Self(v << FRAC_BITS_64)
    }

    /// Constructs `numerator / denominator` with Q48.16 truncation toward zero.
    ///
    /// # Panics
    ///
    /// Panics when `denominator` is zero or the scaled result exceeds Q48.16.
    #[inline]
    #[native(check = "denominator != 0", trap = DivideByZero)]
    #[native(
        check = "{ let raw = (numerator as i128 * SCALE_64 as i128) / denominator as i128; raw >= i64::MIN as i128 && raw <= i64::MAX as i128 }",
        trap = Overflow
    )]
    pub const fn from_ratio(numerator: i64, denominator: i64) -> Self {
        assert!(denominator != 0, "fixed-point denominator must not be zero");
        let raw = (numerator as i128 * SCALE_64 as i128) / denominator as i128;
        assert!(
            raw >= i64::MIN as i128 && raw <= i64::MAX as i128,
            "fixed-point ratio is out of range"
        );
        Self(raw as i64)
    }

    #[inline]
    pub const fn to_int(self) -> i64 {
        self.0 >> FRAC_BITS_64
    }

    #[inline]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    #[inline]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    /// Absolute value, matching `i64::abs`: panics on `i64::MIN` bits in debug
    /// builds, wraps in release builds, and traps with overflow in dynamic
    /// modules.
    #[inline]
    #[native(check = "self.0 != i64::MIN", trap = Overflow)]
    pub const fn abs(self) -> Self {
        if self.0 < 0 { Self(-self.0) } else { self }
    }

    /// Lift a Q24.8 Fixed to Q48.16 Fixed64 (shift left by 8).
    #[inline]
    pub const fn from_fixed(f: Fixed) -> Self {
        Self((f.0 as i64) << 8)
    }

    /// Narrow back to Q24.8 Fixed, saturating on overflow.
    #[inline]
    pub fn to_fixed(self) -> Fixed {
        let shifted = self.0 >> 8;
        let clamped = shifted.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        Fixed(clamped)
    }

    #[inline]
    pub const fn from_f32(v: f32) -> Self {
        Self((v * SCALE_64 as f32) as i64)
    }

    #[inline]
    #[native(no_panic = "float division")]
    pub const fn to_f32(self) -> f32 {
        self.0 as f32 / SCALE_64 as f32
    }

    pub fn sqrt(self) -> Self {
        if self.0 <= 0 {
            return Self::ZERO;
        }
        let n = (self.0 as u128) << FRAC_BITS_64;
        #[cfg(feature = "std")]
        {
            let candidate = ((self.0 as f64 * SCALE_64 as f64).sqrt()) as u64;
            let low = u128::from(candidate);
            let high = low + 1;
            // The input bounds the candidate below 2^40, so both squares fit.
            if low * low <= n && high * high > n {
                return Self(candidate as i64);
            }
        }
        Self(n.isqrt() as i64)
    }

    /// Inverse square root: `1 / sqrt(self)`.
    #[native(no_panic = "the divisor is checked non-zero first")]
    pub fn rsqrt(self) -> Self {
        if self.0 <= 0 {
            return Self(i64::MAX);
        }
        let s = self.sqrt();
        if s.0 == 0 {
            return Self(i64::MAX);
        }
        Self::ONE / s
    }
}

#[mirui::native]
impl Add for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "self.0.checked_add(rhs.0).is_some()", trap = Overflow)]
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

#[mirui::native]
impl AddAssign for Fixed64 {
    #[inline]
    #[native(check = "self.0.checked_add(rhs.0).is_some()", trap = Overflow)]
    fn add_assign(&mut self, rhs: Self) {
        self.0 += rhs.0;
    }
}

#[mirui::native]
impl Sub for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "self.0.checked_sub(rhs.0).is_some()", trap = Overflow)]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

#[mirui::native]
impl SubAssign for Fixed64 {
    #[inline]
    #[native(check = "self.0.checked_sub(rhs.0).is_some()", trap = Overflow)]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 -= rhs.0;
    }
}

#[mirui::native]
impl Mul for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "self.0.checked_mul(rhs.0).is_some()", trap = Overflow)]
    fn mul(self, rhs: Self) -> Self {
        // Plain i64 multiply, matching the pre-Fixed64 `q_mul`. Two Q48.16
        // raws squared fit i64 as long as each side stays under ±2^31,
        // which covers screen-scale matrices; callers that need the wider
        // margin use `mul_wide`.
        Self((self.0 * rhs.0) >> FRAC_BITS_64)
    }
}

#[mirui::native(name = "Fixed64_wide")]
impl Fixed64 {
    /// Q48.16 multiply with i128 intermediate. Pays the software-i128 cost
    /// on 32-bit targets but survives values past ±2^31.
    #[inline]
    pub fn mul_wide(self, rhs: Self) -> Self {
        Self((((self.0 as i128) * (rhs.0 as i128)) >> FRAC_BITS_64) as i64)
    }

    /// Q48.16 divide with i128 intermediate, matching `mul_wide`.
    #[inline]
    #[native(check = "rhs.0 != 0", trap = DivideByZero)]
    pub fn div_wide(self, rhs: Self) -> Self {
        Self((((self.0 as i128) << FRAC_BITS_64) / (rhs.0 as i128)) as i64)
    }

    /// Divide a nonnegative numerator strictly inside a positive unit interval.
    pub(crate) fn div_unit_interval(self, rhs: Self) -> Self {
        debug_assert!(self >= Self::ZERO && self < rhs && rhs <= Self::ONE);
        // The strict endpoint bounds the shifted numerator below 2^32.
        Self(i64::from(((self.0 as u32) << FRAC_BITS_64) / rhs.0 as u32))
    }

    /// Preserve the low word of an integer product, as in `mul_wide`.
    pub(crate) fn wrapping_mul_int(self, rhs: i32) -> Self {
        Self(self.0.wrapping_mul(i64::from(rhs)))
    }
}

#[mirui::native]
impl Div for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "rhs.0 != 0", trap = DivideByZero)]
    #[native(check = "(self.0 << FRAC_BITS_64) != i64::MIN || rhs.0 != -1", trap = Overflow)]
    fn div(self, rhs: Self) -> Self {
        // i64 intermediate same as Fixed::Div: `(self.0 << 16) / rhs.0`
        // overflows when |self.0| > 2^47, well past typical screen values.
        // Use `div_wide` if you hit the ceiling.
        Self((self.0 << FRAC_BITS_64) / rhs.0)
    }
}

#[mirui::native]
impl Neg for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "self.0.checked_neg().is_some()", trap = Overflow)]
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

#[mirui::native(name = "Mul_i64_for_Fixed64")]
impl Mul<i64> for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "self.0.checked_mul(rhs).is_some()", trap = Overflow)]
    fn mul(self, rhs: i64) -> Self {
        Self(self.0 * rhs)
    }
}

#[mirui::native(name = "Div_i64_for_Fixed64")]
impl Div<i64> for Fixed64 {
    type Output = Self;
    #[inline]
    #[native(check = "rhs != 0", trap = DivideByZero)]
    #[native(check = "self.0 != i64::MIN || rhs != -1", trap = Overflow)]
    fn div(self, rhs: i64) -> Self {
        Self(self.0 / rhs)
    }
}

#[mirui::native(name = "From_Fixed_for_Fixed64")]
impl From<Fixed> for Fixed64 {
    #[inline]
    fn from(f: Fixed) -> Self {
        Self::from_fixed(f)
    }
}

#[mirui::native(name = "From_Fixed64_for_Fixed")]
impl From<Fixed64> for Fixed {
    #[inline]
    fn from(f: Fixed64) -> Self {
        f.to_fixed()
    }
}

#[mirui::native]
impl fmt::Debug for Fixed64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fixed64({})", self.to_f32())
    }
}

/// Crate-private access to the integer storage used by fixed-point kernels.
///
/// Keeping this under an explicit namespace makes representation-sensitive
/// code reviewable without exposing raw integers in the public numeric API.
pub(crate) mod storage {
    use super::{Fixed, Fixed64};

    #[inline]
    pub const fn to_i32(value: Fixed) -> i32 {
        value.0
    }

    #[inline]
    pub const fn from_mirx(value: mirx::types::Fixed) -> Fixed {
        let (whole, fractional) = value.to_parts();
        Fixed((whole << super::FRAC_BITS) | (fractional as i32))
    }

    #[inline]
    pub const fn to_mirx(value: Fixed) -> mirx::types::Fixed {
        mirx::types::Fixed::from_ratio(value.0, super::SCALE)
    }

    #[inline]
    pub fn from_mirx64(value: mirx::types::Fixed64) -> Fixed64 {
        let (whole, fractional) = value.to_parts();
        Fixed64((whole << super::FRAC_BITS_64) | i64::from(fractional))
    }

    #[inline]
    pub fn to_mirx64(value: Fixed64) -> mirx::types::Fixed64 {
        mirx::types::Fixed64::from_ratio(value.0, super::SCALE_64)
    }
}

#[inline]
pub(crate) fn checked_scale_q24_8(value: i32, numerator: u16, denominator: u16) -> Option<i32> {
    if denominator == 0 {
        return None;
    }
    if value == 0 || numerator == 0 {
        return Some(0);
    }
    if numerator == denominator {
        return Some(value);
    }
    let prod = i64::from(value) * i64::from(numerator);
    let scaled = if denominator.is_power_of_two() {
        let shift = denominator.trailing_zeros();
        if prod >= 0 {
            prod >> shift
        } else {
            (prod + ((1i64 << shift) - 1)) >> shift
        }
    } else {
        prod / i64::from(denominator)
    };
    i32::try_from(scaled).ok()
}

#[inline]
pub(crate) fn checked_scale_mirx(
    value: mirx::types::Fixed,
    numerator: u16,
    denominator: u16,
) -> Option<Fixed> {
    let raw = checked_scale_q24_8(
        storage::to_i32(storage::from_mirx(value)),
        numerator,
        denominator,
    )?;
    Some(Fixed(raw))
}

#[inline]
pub(crate) const fn to_textflow(value: Fixed) -> i32 {
    value.0
}

#[inline]
pub(crate) const fn from_textflow(value: i32) -> Fixed {
    Fixed(value)
}

#[mirui::native]
impl fmt::Display for Fixed {
    /// The decimal value, `-` before a negative one. With a precision the
    /// exact value is rounded to that many digits as `f64` rounds the same
    /// value (half to even); without one it shows two truncated digits, or
    /// none when the value is whole. Width, fill, alignment, `+` and `0`
    /// pad as for `f64`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// The eight decimal digits of a fraction of 256ths are exact.
        const DIGITS: u32 = 8;
        let negative = self.0 < 0;
        let magnitude = self.0.unsigned_abs();
        let mut int = magnitude >> FRAC_BITS;
        // `frac / 256` as eight decimal digits: 10^8 / 256 = 390625.
        let exact = (magnitude & (SCALE as u32 - 1)) * 390_625;
        let (shown, places) = match f.precision() {
            Some(places) if places < DIGITS as usize => {
                let divisor = 10_u32.pow(DIGITS - places as u32);
                let (mut q, r) = (exact / divisor, exact % divisor);
                let odd = if places == 0 { int & 1 } else { q & 1 };
                if r > divisor / 2 || (r == divisor / 2 && odd == 1) {
                    q += 1;
                }
                if q == 10_u32.pow(places as u32) {
                    int += 1;
                    q = 0;
                }
                (q, places)
            }
            Some(places) => (exact, places),
            None if exact == 0 => (0, 0),
            None => (exact / 1_000_000, 2),
        };
        // The digits written after the point, then the zeros after them.
        let written = places.min(DIGITS as usize);
        let mut int_text = [0_u8; 10];
        let mut start = int_text.len();
        let mut rest = int;
        loop {
            start -= 1;
            int_text[start] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let mut frac_text = [b'0'; DIGITS as usize];
        let mut rest = shown;
        for digit in frac_text[..written].iter_mut().rev() {
            *digit = b'0' + (rest % 10) as u8;
            rest /= 10;
        }
        let sign = if negative {
            "-"
        } else if f.sign_plus() {
            "+"
        } else {
            ""
        };
        let int_text = &int_text[start..];
        let len = sign.len() + int_text.len() + if places > 0 { 1 + places } else { 0 };
        let pad = f.width().unwrap_or(0).saturating_sub(len);
        let body = |f: &mut fmt::Formatter<'_>| -> fmt::Result {
            // ASCII digits.
            f.write_str(core::str::from_utf8(int_text).unwrap_or_default())?;
            if places > 0 {
                f.write_str(".")?;
                f.write_str(core::str::from_utf8(&frac_text[..written]).unwrap_or_default())?;
                for _ in written..places {
                    f.write_str("0")?;
                }
            }
            Ok(())
        };
        let fill = |f: &mut fmt::Formatter<'_>, c: char, n: usize| -> fmt::Result {
            for _ in 0..n {
                fmt::Write::write_char(f, c)?;
            }
            Ok(())
        };
        if f.sign_aware_zero_pad() {
            f.write_str(sign)?;
            fill(f, '0', pad)?;
            return body(f);
        }
        let (before, after) = match f.align() {
            Some(fmt::Alignment::Left) => (0, pad),
            Some(fmt::Alignment::Center) => (pad / 2, pad - pad / 2),
            _ => (pad, 0),
        };
        let c = f.fill();
        fill(f, c, before)?;
        f.write_str(sign)?;
        body(f)?;
        fill(f, c, after)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/fixed.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/types/fixed.rs"]
mod kani_proofs;
