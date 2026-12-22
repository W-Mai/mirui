use super::*;

#[test]
fn integer_products_match_wide_storage_for_extremes_and_random_inputs() {
    let mut seed = 0xC139715B24687ACD_u64;
    for index in 0..65_536 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let raw = match index {
            0 => i64::MIN,
            1 => i64::MAX,
            _ => seed as i64,
        };
        for integer in [
            i32::MIN,
            i32::MAX,
            -65_535,
            -1,
            0,
            1,
            65_535,
            (seed >> 32) as i32,
        ] {
            assert_eq!(
                Fixed64(raw).wrapping_mul_int(integer),
                Fixed64((i128::from(raw) * i128::from(integer)) as i64)
            );
        }
    }
}

#[test]
fn unit_interval_division_matches_wide_for_all_gradient_fractions() {
    for width in 1..=256_i64 {
        let interval = Fixed64(width << 8);
        for raw in 0..interval.0 {
            let numerator = Fixed64(raw);
            assert_eq!(
                numerator.div_unit_interval(interval),
                numerator.div_wide(interval)
            );
        }
    }
    for raw in 1..=65_536 {
        let interval = Fixed64(raw);
        for numerator in [0, raw / 2, raw - 1] {
            let numerator = Fixed64(numerator);
            assert_eq!(
                numerator.div_unit_interval(interval),
                numerator.div_wide(interval)
            );
        }
    }
}

#[test]
fn from_int_roundtrip() {
    assert_eq!(Fixed::from_int(42).to_int(), 42);
    assert_eq!(Fixed::from_int(-7).to_int(), -7);
    assert_eq!(Fixed::from_int(0).to_int(), 0);
}

#[test]
fn ceil_and_round_do_not_overflow_at_checked_upper_bounds() {
    let max_ceil = Fixed::from_bits(i32::MAX - (SCALE - 1));
    assert_eq!(max_ceil.ceil(), max_ceil);
    let below_max_ceil = Fixed::from_bits(i32::MAX - SCALE);
    assert_eq!(below_max_ceil.ceil(), max_ceil);

    let max_round = Fixed::from_bits(i32::MAX - (SCALE >> 1));
    assert_eq!(max_round.round(), max_ceil);
}

#[test]
fn from_f32_roundtrip() {
    let f = Fixed::from_f32(1.5);
    assert_eq!(f.0, 384); // 1.5 * 256
    assert_eq!(f.to_int(), 1);
    assert_eq!(f.round().to_int(), 2);
}

/// `to_int` is arithmetic-shift floor; `trunc_to_int` is toward
/// zero. The asymmetry matters for residue-keeping quantisation
/// (subtract integer part, keep fractional residue with same sign
/// as the original): on `-0.5`, floor gives `-1` and a residue of
/// `+0.5` (sign flip — wrong); trunc gives `0` and `-0.5`.
#[test]
fn trunc_to_int_is_toward_zero() {
    let half = Fixed::from_f32(0.5);
    assert_eq!(half.trunc_to_int(), 0);
    assert_eq!(half.to_int(), 0);

    let neg_half = Fixed::from_f32(-0.5);
    assert_eq!(neg_half.trunc_to_int(), 0);
    assert_eq!(neg_half.to_int(), -1, "to_int floors negatives");

    let one_and_half = Fixed::from_f32(1.5);
    assert_eq!(one_and_half.trunc_to_int(), 1);

    let neg_one_and_half = Fixed::from_f32(-1.5);
    assert_eq!(neg_one_and_half.trunc_to_int(), -1);
    assert_eq!(neg_one_and_half.to_int(), -2, "to_int floors negatives");

    // Residue check: x - from_int(trunc_to_int(x)) keeps the sign of x.
    for raw in [-1500, -100, -1, 0, 1, 100, 1500] {
        let x = Fixed::from_f32(raw as f32 / 1000.0);
        let int = Fixed::from_int(x.trunc_to_int());
        let residue = x - int;
        if x.0 > 0 {
            assert!(
                residue.0 >= 0,
                "residue of {x:?} should be >= 0, got {residue:?}"
            );
        } else if x.0 < 0 {
            assert!(
                residue.0 <= 0,
                "residue of {x:?} should be <= 0, got {residue:?}"
            );
        }
    }
}

#[test]
fn add_sub() {
    let a = Fixed::from_int(10);
    let b = Fixed::from_int(3);
    assert_eq!((a + b).to_int(), 13);
    assert_eq!((a - b).to_int(), 7);
}

#[test]
fn mul_fixed() {
    let a = Fixed::from_f32(2.5);
    let b = Fixed::from_f32(4.0);
    let c = a * b;
    assert_eq!(c.to_int(), 10);
}

#[test]
fn mul_preserves_representable_results_across_the_storage_range() {
    for integer in [-65535, -40000, -32768, -1, 0, 1, 32768, 40000, 65535] {
        let value = Fixed::from_int(integer);
        for fraction in [-255, -192, -128, -1, 0, 1, 128, 192, 255, 256] {
            let factor = Fixed(fraction);
            let expected = ((i64::from(value.0) * i64::from(factor.0)) >> FRAC_BITS) as i32;
            assert_eq!((value * factor).0, expected);
            assert_eq!(value * factor, factor * value);
        }
    }
    for value in [Fixed::MIN, Fixed(i32::MIN + 1), Fixed(-1), Fixed::MAX] {
        assert_eq!(value * Fixed::ONE, value);
        assert_eq!(value * Fixed::HALF, Fixed(value.0 >> 1));
        assert_eq!(Fixed::HALF * value, Fixed(value.0 >> 1));
    }
}

#[test]
fn div_fixed() {
    let a = Fixed::from_int(10);
    let b = Fixed::from_int(4);
    let c = a / b;
    assert_eq!(c.0, 640); // 2.5 * 256
}

#[test]
fn division_preserves_wide_formula_at_native_boundaries() {
    let numerators = [
        i32::MIN,
        i32::MIN + 1,
        i32::MIN / SCALE - 1,
        i32::MIN / SCALE,
        i32::MIN / SCALE + 1,
        -257,
        -256,
        -1,
        0,
        1,
        255,
        256,
        i32::MAX / SCALE - 1,
        i32::MAX / SCALE,
        i32::MAX / SCALE + 1,
        i32::MAX,
    ];
    let denominators = [
        i32::MIN,
        -65_537,
        -257,
        -256,
        -1,
        1,
        2,
        255,
        256,
        65_537,
        i32::MAX,
    ];
    let check = |a: i32, b: i32| {
        let expected = ((i64::from(a) << FRAC_BITS) / i64::from(b)) as i32;
        assert_eq!((Fixed(a) / Fixed(b)).0, expected);
        if let Some(quotient) = native_fixed_quotient(a, b) {
            assert_eq!(quotient, expected);
        }
    };
    assert_eq!(native_fixed_quotient(i32::MIN / SCALE, -1), None);
    assert_eq!(native_fixed_quotient(1, 0), None);
    assert_eq!(native_fixed_quotient(i32::MAX / SCALE + 1, 1), None);
    for a in numerators {
        for b in denominators {
            check(a, b);
        }
    }
    let mut seed = 0x1b50_2d93_59ec_8471u64;
    for _ in 0..20_000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let a = (seed >> 32) as i32;
        let b = (seed as i32) | 1;
        check(a, b);
        check(a >> 8, b);
    }
}

#[test]
#[should_panic]
fn division_by_zero_still_panics() {
    let _ = Fixed::ONE / Fixed::ZERO;
}

#[test]
fn mul_int() {
    let a = Fixed::from_f32(1.5);
    assert_eq!((a * 3).to_int(), 4); // 1.5 * 3 = 4.5 → 4
    assert_eq!((a * 3).round().to_int(), 5); // rounds to 5
}

#[test]
fn neg() {
    let a = Fixed::from_int(5);
    assert_eq!((-a).to_int(), -5);
}

#[test]
fn ord() {
    let a = Fixed::from_f32(1.5);
    let b = Fixed::from_int(2);
    assert!(a < b);
    assert!(b > a);
}

#[test]
fn display() {
    let a = Fixed::from_int(42);
    assert_eq!(alloc::format!("{a}"), "42");
    let b = Fixed::from_f32(1.5);
    assert_eq!(alloc::format!("{b}"), "1.50");
    for (raw, text) in [
        (-320, "-1.25"),
        (-128, "-0.50"),
        (-1, "-0.00"),
        (-768, "-3"),
        (1, "0.00"),
        (i32::MIN, "-8388608"),
        (i32::MAX, "8388607.99"),
    ] {
        assert_eq!(alloc::format!("{}", Fixed(raw)), text, "{raw}");
    }
}

#[test]
fn display_with_a_precision_matches_f64() {
    let mut raws: alloc::vec::Vec<i32> = (-70_000..=70_000).step_by(7).collect();
    raws.extend((-1024..=1024).chain([i32::MIN, i32::MIN + 1, i32::MAX, i32::MAX - 1]));
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    for _ in 0..20_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        raws.push(seed as i32);
    }
    for raw in raws {
        let (fixed, wide) = (Fixed(raw), f64::from(raw) / 256.0);
        for places in 0..=10 {
            assert_eq!(
                alloc::format!("{fixed:.places$}"),
                alloc::format!("{wide:.places$}"),
                "{raw} at {places}"
            );
        }
        assert_eq!(
            alloc::format!("{fixed:+012.3}|{fixed:>12.2}|{fixed:*^13.1}|{fixed:<9.0}"),
            alloc::format!("{wide:+012.3}|{wide:>12.2}|{wide:*^13.1}|{wide:<9.0}"),
            "{raw}"
        );
    }
}

#[test]
fn sqrt_returns_value_in_fixed_space() {
    // sqrt(25) must equal 5 in Fixed semantics, not 5/256 ≈ 0.02.
    assert_eq!(Fixed::from_int(25).sqrt().to_int(), 5);
    assert_eq!(Fixed::from_int(100).sqrt().to_int(), 10);
    // Non-square: sqrt(2) ≈ 1.414, expect within 1/256.
    let s = Fixed::from_int(2).sqrt().to_f32();
    assert!((s - core::f32::consts::SQRT_2).abs() < 0.01);
}

#[test]
fn square_roots_preserve_integer_floor_at_fractional_and_range_boundaries() {
    fn check(raw: i64) {
        let root = Fixed64(raw).sqrt().0 as u128;
        let n = (raw as u128) << FRAC_BITS_64;
        assert!(root * root <= n, "wide raw={raw}");
        assert!((root + 1) * (root + 1) > n, "wide raw={raw}");
        if raw <= i32::MAX as i64 {
            let root = Fixed(raw as i32).sqrt().0 as u64;
            let n = (raw as u64) << FRAC_BITS;
            assert!(root * root <= n, "narrow raw={raw}");
            assert!((root + 1) * (root + 1) > n, "narrow raw={raw}");
        }
    }
    for raw in 0..4096 {
        check(raw);
    }
    for shift in 1..63 {
        let raw = 1_i64 << shift;
        for delta in -1..=1 {
            check(raw + delta);
        }
    }
    check(i32::MAX as i64);
    check(i64::MAX);
    for raw in [-1, i32::MIN as i64, i64::MIN] {
        assert_eq!(Fixed64(raw).sqrt(), Fixed64::ZERO);
    }
    assert_eq!(Fixed(-1).sqrt(), Fixed::ZERO);
    assert_eq!(Fixed(i32::MIN).sqrt(), Fixed::ZERO);
}

#[test]
fn square_roots_match_integer_reference_across_dense_and_near_square_inputs() {
    let check = |raw: i64| {
        assert_eq!(
            Fixed64(raw).sqrt().0,
            ((raw as u128) << FRAC_BITS_64).isqrt() as i64
        );
    };
    for raw in 0..=1_048_576 {
        check(raw);
    }
    let mut seed = 0x7A6C_5219_93DB_17E5_u64;
    for bits in 0..=62 {
        let mask = (1_u64 << bits).wrapping_sub(1);
        for _ in 0..4096 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let raw = (seed & mask) as i64;
            check(raw);
            let root = ((raw as u128) << FRAC_BITS_64).isqrt();
            let boundary = ((root * root) >> FRAC_BITS_64) as i64;
            for neighbor in [
                boundary.saturating_sub(1).max(0),
                boundary,
                boundary.saturating_add(1),
            ] {
                check(neighbor);
            }
        }
    }
    // Floating conversion rounds this input up to a square; the integer guard rejects it.
    assert_eq!(Fixed64((1_i64 << 62) - 1).sqrt().0, (1_i64 << 39) - 1);
    check(i64::MAX);
}

#[test]
fn rsqrt_accuracy() {
    let cases: [(i32, f32); 5] = [
        (1, 1.0),
        (4, 0.5),
        (2, core::f32::consts::FRAC_1_SQRT_2),
        (9, 1.0 / 3.0),
        (16, 0.25),
    ];
    for (input, expected) in cases {
        let got = Fixed::from_int(input).rsqrt().to_f32();
        let err = (got - expected).abs() / expected;
        assert!(
            err < 0.02,
            "rsqrt({input}) = {got}, expected {expected}, err = {err:.3}"
        );
    }
}

#[test]
fn rsqrt_fixed64_accuracy() {
    let cases: [(i32, f32); 4] = [(1, 1.0), (4, 0.5), (9, 1.0 / 3.0), (16, 0.25)];
    for (input, expected) in cases {
        let got = Fixed64::from_fixed(Fixed::from_int(input)).rsqrt().to_f32();
        let err = (got - expected).abs() / expected;
        assert!(
            err < 0.02,
            "Fixed64::rsqrt({input}) = {got}, expected {expected}, err = {err:.3}"
        );
    }
}

#[test]
fn consts() {
    assert_eq!(Fixed::MAX.to_f32(), i32::MAX as f32 / 256.0);
    assert_eq!(Fixed::MIN.to_f32(), i32::MIN as f32 / 256.0);
    // PI: 3.14159 → Fixed raw 804 → 3.140625, error ~0.001
    assert!((Fixed::PI.to_f32() - core::f32::consts::PI).abs() < 0.002);
}

#[test]
fn sin_deg_known_values() {
    let cases = [
        (0, 0.0f32),
        (30, 0.5),
        (45, core::f32::consts::FRAC_1_SQRT_2),
        (60, 0.8660),
        (90, 1.0),
        (180, 0.0),
        (270, -1.0),
        (360, 0.0),
    ];
    for (deg, expected) in cases {
        let got = Fixed::sin_deg(Fixed::from_int(deg)).to_f32();
        assert!(
            (got - expected).abs() < 0.01,
            "sin({deg}°) = {got}, expected {expected}"
        );
    }
}

#[test]
fn sin_deg_negative_and_large() {
    let a = Fixed::sin_deg(Fixed::from_int(-30)).to_f32();
    assert!((a - -0.5).abs() < 0.01);
    let b = Fixed::sin_deg(Fixed::from_int(390)).to_f32();
    assert!((b - 0.5).abs() < 0.01);
}

#[test]
fn cos_deg_known_values() {
    let cases = [(0, 1.0f32), (60, 0.5), (90, 0.0), (180, -1.0), (270, 0.0)];
    for (deg, expected) in cases {
        let got = Fixed::cos_deg(Fixed::from_int(deg)).to_f32();
        assert!(
            (got - expected).abs() < 0.01,
            "cos({deg}°) = {got}, expected {expected}"
        );
    }
}

#[test]
fn sin_cos_pythagorean() {
    for deg in (0..360).step_by(15) {
        let s = Fixed::sin_deg(Fixed::from_int(deg));
        let c = Fixed::cos_deg(Fixed::from_int(deg));
        let sum = (s * s + c * c).to_f32();
        assert!((sum - 1.0).abs() < 0.03, "sin²+cos² at {deg}° = {sum}");
    }
}

#[test]
fn div_does_not_overflow_for_large_dividend() {
    assert_eq!(
        (Fixed::from_int(64000) / Fixed::from_int(100)).to_int(),
        640
    );
}

#[test]
fn div_precision_past_old_ceiling() {
    let q = (Fixed::from_int(1_000_000) / Fixed::from_int(7)).to_f32();
    assert!((q - 1_000_000.0 / 7.0).abs() < 1.0);
}

#[test]
fn checked_scale_ratio_preserves_fractional_font_units() {
    let value = Fixed::from_ratio(625, 2);
    assert_eq!(
        checked_scale_q24_8(value.0, 24, 1_000),
        Some(Fixed::from_ratio(15, 2).0)
    );
}

#[test]
fn checked_scale_ratio_rejects_zero_denominator_and_overflow() {
    assert_eq!(checked_scale_q24_8(Fixed::ONE.0, 1, 0), None);
    assert_eq!(checked_scale_q24_8(Fixed::MAX.0, u16::MAX, 1), None);
}

#[test]
fn fixed64_from_to_int() {
    assert_eq!(Fixed64::from_int(42).to_int(), 42);
    assert_eq!(Fixed64::from_int(-7).to_int(), -7);
}

#[test]
fn fixed64_arithmetic() {
    let a = Fixed64::from_int(10);
    let b = Fixed64::from_int(3);
    assert_eq!((a + b).to_int(), 13);
    assert_eq!((a - b).to_int(), 7);
    assert_eq!((a * b).to_int(), 30);
    let div = (a / b).to_f32();
    assert!((div - 10.0 / 3.0).abs() < 1e-4);
}

#[test]
fn fixed64_mul_preserves_small_values() {
    // 0.00125 · 800 = 1. Q24.8 (Fixed) rounds 0.00125 to 0, so the
    // product collapses; Q48.16 (Fixed64) keeps 82 raw (≈0.00125).
    let small = Fixed64::from_f32(0.00125);
    let big = Fixed64::from_int(800);
    assert!((small * big).to_f32() > 0.9);
}

#[test]
fn fixed64_fixed_roundtrip() {
    let f = Fixed::from_f32(123.45);
    let wide = Fixed64::from_fixed(f);
    assert_eq!(wide.to_fixed(), f);
}

#[test]
fn fixed64_mul_wide_avoids_i64_overflow() {
    // Plain Mul uses i64 intermediates and would wrap here; mul_wide
    // upcasts to i128 so 1_000_000² survives.
    let a = Fixed64::from_f32(1_000_000.0);
    let b = Fixed64::from_f32(1_000_000.0);
    let c = a.mul_wide(b);
    assert!((c.to_f32() - 1e12).abs() / 1e12 < 1e-3);
}

#[test]
fn fixed64_sqrt_matches_fixed_within_tolerance() {
    let v = Fixed::from_int(169);
    let r_narrow = v.sqrt();
    let r_wide = Fixed64::from_fixed(v).sqrt().to_fixed();
    assert!((r_narrow - r_wide).abs() < Fixed::from_ratio(1, 64));
}

#[test]
fn atan2_known_angles() {
    let pi = Fixed::PI;
    let half = pi / 2;
    let quarter = pi / 4;
    // Tolerance: 3 LSB ≈ 0.012 rad ≈ 0.7° — well below the
    // ROTATE_THRESHOLD (0.1 rad) used downstream.
    let tol = 3;

    let cases = [
        (Fixed::ZERO, Fixed::from_int(1), Fixed::ZERO), // +x
        (Fixed::from_int(1), Fixed::from_int(1), quarter), // +x+y
        (Fixed::from_int(1), Fixed::ZERO, half),        // +y
        (Fixed::from_int(1), Fixed::from_int(-1), pi - quarter), // -x+y
        (Fixed::ZERO, Fixed::from_int(-1), pi),         // -x
        (Fixed::from_int(-1), Fixed::from_int(-1), -(pi - quarter)),
        (Fixed::from_int(-1), Fixed::ZERO, -half), // -y
        (Fixed::from_int(-1), Fixed::from_int(1), -quarter), // +x-y
    ];
    for (y, x, expect) in cases {
        let got = Fixed::atan2(y, x);
        let err = (got - expect).abs().0;
        assert!(
            err <= tol,
            "atan2({:?}, {:?}) = {:?}, want {:?}, err {} LSB",
            y,
            x,
            got,
            expect,
            err,
        );
    }
}

#[test]
fn atan2_zero_at_origin() {
    assert_eq!(Fixed::atan2(Fixed::ZERO, Fixed::ZERO), Fixed::ZERO);
}

#[test]
fn golden_ratio_conjugate_is_near_expected_range() {
    let v = Fixed::golden_ratio_conjugate();
    assert!(v > Fixed::from_int(3) / Fixed::from_int(5));
    assert!(v < Fixed::from_int(5) / Fixed::from_int(8));
}

#[test]
fn fixed_compares_directly_with_i32_without_overflow() {
    let w = Fixed::from_int(400);
    assert!(w == 400);
    assert!(400 == w);
    assert!(w > 399);
    assert!(399 < w);
    assert!(w < 401);
    assert!(401 > w);

    let frac = Fixed::from_f32(399.5);
    assert!(frac < 400);
    assert!(frac > 399);
    assert!(frac != 399);
    assert!(frac != 400);

    // Extreme i32 bounds must not wrap in Q24.8 scaling.
    assert!(Fixed::MAX < i32::MAX);
    assert!(Fixed::MIN > i32::MIN);
    assert!(i32::MAX > Fixed::MAX);
    assert!(i32::MIN < Fixed::MIN);
}

#[test]
fn abs_in_range_and_near_min_bounds() {
    assert_eq!(Fixed::ZERO.abs(), Fixed::ZERO);
    assert_eq!(Fixed::from_bits(-1).abs(), Fixed::from_bits(1));
    assert_eq!(Fixed::MAX.abs(), Fixed::MAX);
    assert_eq!((Fixed::MIN + Fixed::from_bits(1)).abs(), Fixed::MAX);

    let min64 = Fixed64::from_bits(i64::MIN);
    let max64 = Fixed64::from_bits(i64::MAX);
    assert_eq!(Fixed64::ZERO.abs(), Fixed64::ZERO);
    assert_eq!(Fixed64::from_bits(-1).abs(), Fixed64::from_bits(1));
    assert_eq!(max64.abs(), max64);
    assert_eq!((min64 + Fixed64::from_bits(1)).abs(), max64);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic]
fn fixed_abs_min_panics_in_debug() {
    let _ = Fixed::MIN.abs();
}

#[test]
#[cfg(debug_assertions)]
#[should_panic]
fn fixed64_abs_min_panics_in_debug() {
    let _ = Fixed64::from_bits(i64::MIN).abs();
}

#[test]
#[cfg(not(debug_assertions))]
fn fixed_abs_min_wraps_in_release() {
    assert_eq!(Fixed::MIN.abs(), Fixed::MIN);
    assert_eq!(
        Fixed64::from_bits(i64::MIN).abs(),
        Fixed64::from_bits(i64::MIN)
    );
}

#[test]
fn checked_scale_q24_8_matches_i64_division_including_signed_and_power_of_two() {
    let values = [
        i32::MIN,
        i32::MIN + 1,
        -1_000_003,
        -257,
        -256,
        -9,
        -8,
        -7,
        -1,
        0,
        1,
        7,
        8,
        9,
        256,
        257,
        1_000_003,
        i32::MAX - 1,
        i32::MAX,
    ];
    let nums = [0u16, 1, 7, 8, 13, 30, 72, 256, 1024, u16::MAX];
    let dens = [0u16, 1, 2, 4, 8, 16, 256, 1000, 1024, 2048, u16::MAX];
    for value in values {
        for num in nums {
            for den in dens {
                let expected = i64::from(value)
                    .checked_mul(i64::from(num))
                    .and_then(|prod| prod.checked_div(i64::from(den)))
                    .and_then(|q| i32::try_from(q).ok());
                assert_eq!(
                    checked_scale_q24_8(value, num, den),
                    expected,
                    "value={value} num={num} den={den}"
                );
            }
        }
    }
}
