use super::{Fixed, checked_scale_q24_8};

/// Verify truncated-toward-zero quotient `q == a / b` without introducing a
/// second 64-bit divider into the SAT formula: Euclidean uniqueness states
/// `q == a / b` iff `r = a - q * b` has `|r| < |b|` and `r == 0 || sign(r) == sign(a)`.
fn is_exact_trunc_quotient(dividend: i128, divisor: i128, quotient: i128) -> bool {
    let rem = dividend - quotient * divisor;
    rem.abs() < divisor.abs() && (rem == 0 || (rem > 0) == (dividend > 0))
}

#[kani::proof]
fn proof_checked_ratio_exact_and_no_panic() {
    let numerator: i32 = kani::any();
    let denominator: i32 = kani::any();
    // Bounded small denominators keep SAT solving sub-second while still
    // exercising zero, negative, sign-boundary, and i32-overflow paths.
    kani::assume((-16..=16).contains(&denominator));

    let result = Fixed::checked_ratio(numerator, denominator);
    if denominator == 0 {
        assert_eq!(result, None);
        return;
    }

    let dividend = i128::from(numerator) * 256;
    let divisor = i128::from(denominator);
    match result {
        Some(fixed) => {
            assert!(is_exact_trunc_quotient(
                dividend,
                divisor,
                i128::from(fixed.to_bits()),
            ));
        }
        None => {
            // Result must genuinely exceed the i32 range.
            let min_bound = i128::from(i32::MIN);
            let max_bound = i128::from(i32::MAX);
            if divisor > 0 {
                assert!(
                    dividend <= (min_bound - 1) * divisor || dividend >= (max_bound + 1) * divisor
                );
            } else {
                assert!(
                    dividend >= (min_bound - 1) * divisor || dividend <= (max_bound + 1) * divisor
                );
            }
        }
    }
}

#[kani::proof]
fn proof_floor_ceil_round_trunc_invariants() {
    let bits: i32 = kani::any();
    let x = Fixed::from_bits(bits);

    let fl = x.floor();
    assert!(fl.is_integer());
    assert!(fl <= x);
    let frac = i64::from(x.to_bits()) - i64::from(fl.to_bits());
    assert!((0..256).contains(&frac));
    assert_eq!(fl.to_int(), x.to_int());
    assert_eq!(i64::from(x.fract().to_bits()), frac);

    if bits <= i32::MAX - 255 {
        let ce = x.ceil();
        assert!(ce.is_integer());
        assert!(ce >= x);
        let diff = i64::from(ce.to_bits()) - i64::from(x.to_bits());
        assert!((0..256).contains(&diff));
        if x.is_integer() {
            assert_eq!(fl, ce);
        } else {
            assert_eq!(i64::from(ce.to_bits()) - i64::from(fl.to_bits()), 256);
        }
    }

    if bits <= i32::MAX - 128 {
        let rd = x.round();
        assert!(rd.is_integer());
        assert!(rd >= fl);
        let delta = i64::from(rd.to_bits()) - i64::from(fl.to_bits());
        assert!(delta == 0 || delta == 256);
    }

    if bits != i32::MIN {
        let tr = x.trunc_to_int();
        if bits >= 0 {
            assert_eq!(tr, x.to_int());
        } else {
            assert_eq!(tr, -((-x).to_int()));
        }
    }
}

#[kani::proof]
fn proof_checked_scale_q24_8_pow2_shift_matches_exact_division() {
    let value: i32 = kani::any();
    let numerator: u16 = kani::any();
    let shift: u32 = kani::any();
    kani::assume(shift < 16);
    let denominator: u16 = 1u16 << shift;

    // Proves across the full 2^32 * 2^16 * 16 domain that the signed bit-shift
    // fast path produces the exact truncated-toward-zero quotient with zero overflow.
    let actual = checked_scale_q24_8(value, numerator, denominator);
    let dividend = i128::from(value) * i128::from(numerator);
    let divisor = i128::from(denominator);

    match actual {
        Some(q) => {
            assert!(is_exact_trunc_quotient(dividend, divisor, i128::from(q)));
        }
        None => {
            assert!(
                dividend <= (i128::from(i32::MIN) - 1) * divisor
                    || dividend >= (i128::from(i32::MAX) + 1) * divisor
            );
        }
    }
}

#[kani::proof]
fn proof_checked_scale_q24_8_edge_cases() {
    let value: i32 = kani::any();
    let numerator: u16 = kani::any();
    assert_eq!(checked_scale_q24_8(value, numerator, 0), None);
    if numerator > 0 {
        assert_eq!(
            checked_scale_q24_8(value, numerator, numerator),
            Some(value)
        );
        assert_eq!(checked_scale_q24_8(0, numerator, numerator), Some(0));
    }
    let denominator: u16 = kani::any();
    if denominator > 0 {
        assert_eq!(checked_scale_q24_8(value, 0, denominator), Some(0));
        assert_eq!(checked_scale_q24_8(0, numerator, denominator), Some(0));
    }
}
