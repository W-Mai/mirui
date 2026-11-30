use mirui::types::{Color, Fixed, Fixed64};

pub const PI: Fixed = Fixed::PI;
pub const HALF_PI: Fixed = Fixed::from_ratio(157, 100);
pub const TAU: Fixed = Fixed::from_ratio(628, 100);

#[inline]
pub const fn fx(num: i32, den: i32) -> Fixed {
    Fixed::from_ratio(num, den)
}

#[inline]
pub const fn fxi(v: i32) -> Fixed {
    Fixed::from_int(v)
}

#[inline]
pub fn sin(x: Fixed) -> Fixed {
    Fixed::sin_rad(x)
}

#[inline]
pub fn cos(x: Fixed) -> Fixed {
    Fixed::cos_rad(x)
}

#[inline]
pub fn atan2(y: Fixed, x: Fixed) -> Fixed {
    Fixed::atan2(y, x)
}

#[inline]
pub fn sqrt(x: Fixed) -> Fixed {
    if x <= Fixed::ZERO {
        Fixed::ZERO
    } else {
        x.sqrt()
    }
}

#[inline]
pub fn abs(x: Fixed) -> Fixed {
    x.abs()
}

#[inline]
pub fn clamp(x: Fixed, lo: Fixed, hi: Fixed) -> Fixed {
    x.clamp(lo, hi)
}

#[inline]
pub fn lerp(a: Fixed, b: Fixed, t: Fixed) -> Fixed {
    let t = clamp(t, Fixed::ZERO, Fixed::ONE);
    let diff = Fixed64::from_fixed(b - a);
    let step = diff.mul_wide(Fixed64::from_fixed(t)).to_fixed();
    a + step
}

#[inline]
pub fn mul_wide(a: Fixed, b: Fixed) -> Fixed {
    Fixed64::from_fixed(a)
        .mul_wide(Fixed64::from_fixed(b))
        .to_fixed()
}

#[inline]
pub fn div_wide(a: Fixed, b: Fixed) -> Fixed {
    if b.is_zero() {
        Fixed::ZERO
    } else {
        Fixed64::from_fixed(a)
            .div_wide(Fixed64::from_fixed(b))
            .to_fixed()
    }
}

/// Squared 2D distance in `Fixed64` so large offsets never overflow `Fixed`.
#[inline]
pub fn dist2_wide(dx: Fixed, dz: Fixed) -> Fixed64 {
    let x = Fixed64::from_fixed(dx);
    let z = Fixed64::from_fixed(dz);
    x.mul_wide(x) + z.mul_wide(z)
}

#[inline]
pub fn smoothstep(edge0: Fixed, edge1: Fixed, x: Fixed) -> Fixed {
    let span = edge1 - edge0;
    if abs(span) < fx(1, 128) {
        return if x < edge0 { Fixed::ZERO } else { Fixed::ONE };
    }
    let t = clamp(div_wide(x - edge0, span), Fixed::ZERO, Fixed::ONE);
    let t2 = mul_wide(t, t);
    mul_wide(t2, fxi(3) - t * 2)
}

#[inline]
pub fn wrap_angle(mut a: Fixed) -> Fixed {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

#[inline]
pub fn lerp_angle(a: Fixed, b: Fixed, t: Fixed) -> Fixed {
    wrap_angle(a + mul_wide(wrap_angle(b - a), clamp(t, Fixed::ZERO, Fixed::ONE)))
}

#[inline]
pub fn lerp_color(a: Color, b: Color, t: Fixed) -> Color {
    let k = (clamp(t, Fixed::ZERO, Fixed::ONE) * 256)
        .to_int()
        .clamp(0, 256);
    let inv = 256 - k;
    Color::rgba(
        ((i32::from(a.r) * inv + i32::from(b.r) * k) >> 8) as u8,
        ((i32::from(a.g) * inv + i32::from(b.g) * k) >> 8) as u8,
        ((i32::from(a.b) * inv + i32::from(b.b) * k) >> 8) as u8,
        ((i32::from(a.a) * inv + i32::from(b.a) * k) >> 8) as u8,
    )
}

#[inline]
pub const fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// Deterministic hash returning `Fixed` in `[0, 1)`.
#[inline]
pub const fn hash2(seed: u32, ix: i32, iz: i32) -> Fixed {
    let h = hash_u32(
        seed ^ (ix as u32).wrapping_mul(0x9e37_79b1) ^ (iz as u32).wrapping_mul(0x85eb_ca77),
    );
    Fixed::from_ratio((h & 0xff) as i32, 256)
}

/// Deterministic 2D value noise in `[0, 1]` using pure `Fixed` arithmetic.
pub fn noise2(seed: u32, x: Fixed, z: Fixed) -> Fixed {
    let fx_floor = x.floor();
    let fz_floor = z.floor();
    let ix = fx_floor.to_int();
    let iz = fz_floor.to_int();
    let tx = x - fx_floor;
    let tz = z - fz_floor;
    let ux = tx * tx * (fxi(3) - tx * 2);
    let uz = tz * tz * (fxi(3) - tz * 2);

    let a = hash2(seed, ix, iz);
    let b = hash2(seed, ix + 1, iz);
    let c = hash2(seed, ix, iz + 1);
    let d = hash2(seed, ix + 1, iz + 1);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uz)
}

/// Multi-octave FBM noise in `[0, 1]`.
pub fn fbm2(seed: u32, mut x: Fixed, mut z: Fixed, octaves: u8) -> Fixed {
    let mut sum = Fixed::ZERO;
    let mut amp = Fixed::HALF;
    let mut norm = Fixed::ZERO;
    for i in 0..octaves {
        sum += amp * noise2(seed.wrapping_add(u32::from(i) * 1013), x, z);
        norm += amp;
        x = x * 2;
        z = z * 2;
        amp = amp / 2;
    }
    if norm.is_positive() {
        div_wide(sum, norm)
    } else {
        Fixed::HALF
    }
}

/// Ridged multifractal noise in `[0, 1]` for sharp peaks and crags.
pub fn ridged_fbm2(seed: u32, mut x: Fixed, mut z: Fixed, octaves: u8) -> Fixed {
    let mut sum = Fixed::ZERO;
    let mut amp = Fixed::HALF;
    let mut norm = Fixed::ZERO;
    for i in 0..octaves {
        let n = noise2(seed.wrapping_add(u32::from(i) * 2027), x, z);
        let r = Fixed::ONE - abs(n * 2 - Fixed::ONE);
        sum += amp * (r * r);
        norm += amp;
        x = x * 2;
        z = z * 2;
        amp = amp / 2;
    }
    if norm.is_positive() {
        div_wide(sum, norm)
    } else {
        Fixed::ZERO
    }
}

/// Pure integer floor-modulo for `Fixed` values (always in `[0, period)`).
#[inline]
pub fn rem_euclid_fixed(v: Fixed, period: Fixed) -> Fixed {
    if !period.is_positive() {
        return Fixed::ZERO;
    }
    let q = div_wide(v, period).floor();
    let r = v - mul_wide(q, period);
    if r < Fixed::ZERO { r + period } else { r }
}
