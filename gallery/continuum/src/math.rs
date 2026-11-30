use mirui::types::{Color, Fixed};

pub const PI: f32 = core::f32::consts::PI;
pub const TAU: f32 = core::f32::consts::TAU;

#[inline]
pub fn sin(x: f32) -> f32 {
    libm::sinf(x)
}

#[inline]
pub fn cos(x: f32) -> f32 {
    libm::cosf(x)
}

#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

#[inline]
pub fn sqrt(x: f32) -> f32 {
    libm::sqrtf(x.max(0.0))
}

#[inline]
pub fn floor(x: f32) -> f32 {
    libm::floorf(x)
}

#[inline]
pub fn ceil(x: f32) -> f32 {
    libm::ceilf(x)
}

#[inline]
pub fn abs(x: f32) -> f32 {
    libm::fabsf(x)
}

#[inline]
pub fn clamp(x: f32, lo: f32, hi: f32) -> f32 {
    x.max(lo).min(hi)
}

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if abs(edge1 - edge0) < 1e-6 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn wrap_angle(mut a: f32) -> f32 {
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

#[inline]
pub fn rad_to_deg(rad: f32) -> f32 {
    rad * (180.0 / PI)
}

#[inline]
pub fn deg_to_rad(deg: f32) -> f32 {
    deg * (PI / 180.0)
}

#[inline]
pub fn to_fixed(v: f32) -> Fixed {
    Fixed::from_f32(v)
}

#[inline]
pub fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = clamp(t, 0.0, 1.0);
    Color::rgba(
        lerp(a.r as f32, b.r as f32, t) as u8,
        lerp(a.g as f32, b.g as f32, t) as u8,
        lerp(a.b as f32, b.b as f32, t) as u8,
        lerp(a.a as f32, b.a as f32, t) as u8,
    )
}

#[inline]
pub fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

#[inline]
pub fn hash2(seed: u32, ix: i32, iz: i32) -> f32 {
    let h = hash_u32(
        seed ^ (ix as u32).wrapping_mul(0x9e37_79b1) ^ (iz as u32).wrapping_mul(0x85eb_ca77),
    );
    (h & 0x00ff_ffff) as f32 * (1.0 / 16_777_216.0)
}

/// Deterministic 2D value noise in `[0.0, 1.0]`.
pub fn noise2(seed: u32, x: f32, z: f32) -> f32 {
    let fx = floor(x);
    let fz = floor(z);
    let ix = fx as i32;
    let iz = fz as i32;
    let tx = x - fx;
    let tz = z - fz;
    let ux = tx * tx * (3.0 - 2.0 * tx);
    let uz = tz * tz * (3.0 - 2.0 * tz);

    let a = hash2(seed, ix, iz);
    let b = hash2(seed, ix + 1, iz);
    let c = hash2(seed, ix, iz + 1);
    let d = hash2(seed, ix + 1, iz + 1);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uz)
}

/// Multi-octave FBM noise in `[0.0, 1.0]`.
pub fn fbm2(seed: u32, mut x: f32, mut z: f32, octaves: u8) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    for i in 0..octaves {
        sum += amp * noise2(seed.wrapping_add(u32::from(i) * 1013), x, z);
        norm += amp;
        x *= 2.03;
        z *= 2.01;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

/// Ridged multifractal noise in `[0.0, 1.0]` for sharp mountain peaks and crags.
pub fn ridged_fbm2(seed: u32, mut x: f32, mut z: f32, octaves: u8) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    for i in 0..octaves {
        let n = noise2(seed.wrapping_add(u32::from(i) * 2027), x, z);
        let r = 1.0 - abs(n * 2.0 - 1.0);
        sum += amp * r * r;
        norm += amp;
        x *= 2.05;
        z *= 1.97;
        amp *= 0.5;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}
