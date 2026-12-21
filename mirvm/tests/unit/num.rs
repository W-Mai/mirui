use super::*;

fn roundtrip(num: Num) -> Num {
    let mut slots = [Val::UNIT; 2];
    let n = num.write(&mut slots);
    assert_eq!(n, usize::from(num.kind().slots()));
    Num::read(num.kind(), &slots[..n]).unwrap()
}

fn vm_cast(num: Num, to: NumKind) -> Num {
    let mut slots = [Val::UNIT; 2];
    let n = num.write(&mut slots);
    let decoded = Num::read(num.kind(), &slots[..n]).unwrap();
    let mut out = [Val::UNIT; 2];
    let m = decoded.cast(to).write(&mut out);
    Num::read(to, &out[..m]).unwrap()
}

fn vm_arith(a: Num, op: ArithOp, b: Num) -> Result<Num, NumFault> {
    roundtrip(a).arith(op, roundtrip(b)).map(roundtrip)
}

/// Equality that compares floats by bit pattern (NaN == NaN).
fn same(a: Num, b: Num) -> bool {
    match (a, b) {
        (Num::F32(x), Num::F32(y)) => x.to_bits() == y.to_bits(),
        (Num::F64(x), Num::F64(y)) => x.to_bits() == y.to_bits(),
        _ => a == b,
    }
}

macro_rules! cast_matrix {
    ($values:expr, $src:ident: $sty:ty) => {
        for v in $values {
            let src = Num::$src(v);
            assert_eq!(vm_cast(src, NumKind::I8), Num::I8(v as i8), "{v:?} as i8");
            assert_eq!(
                vm_cast(src, NumKind::I16),
                Num::I16(v as i16),
                "{v:?} as i16"
            );
            assert_eq!(
                vm_cast(src, NumKind::I32),
                Num::I32(v as i32),
                "{v:?} as i32"
            );
            assert_eq!(
                vm_cast(src, NumKind::I64),
                Num::I64(v as i64),
                "{v:?} as i64"
            );
            assert_eq!(vm_cast(src, NumKind::U8), Num::U8(v as u8), "{v:?} as u8");
            assert_eq!(
                vm_cast(src, NumKind::U16),
                Num::U16(v as u16),
                "{v:?} as u16"
            );
            assert_eq!(
                vm_cast(src, NumKind::U32),
                Num::U32(v as u32),
                "{v:?} as u32"
            );
            assert_eq!(
                vm_cast(src, NumKind::U64),
                Num::U64(v as u64),
                "{v:?} as u64"
            );
            let f = vm_cast(src, NumKind::F32);
            assert!(same(f, Num::F32(v as f32)), "{v:?} as f32: {f:?}");
            let d = vm_cast(src, NumKind::F64);
            assert!(same(d, Num::F64(v as f64)), "{v:?} as f64: {d:?}");
        }
    };
}

const I_EDGES: [i64; 12] = [
    0,
    1,
    -1,
    127,
    -128,
    255,
    32767,
    -32769,
    i32::MAX as i64,
    i32::MIN as i64,
    i64::MAX,
    i64::MIN,
];

#[test]
fn integer_as_conversions_match_native() {
    cast_matrix!(I_EDGES.map(|v| v as i8), I8: i8);
    cast_matrix!(I_EDGES.map(|v| v as i16), I16: i16);
    cast_matrix!(I_EDGES.map(|v| v as i32), I32: i32);
    cast_matrix!(I_EDGES, I64: i64);
    cast_matrix!(I_EDGES.map(|v| v as u8), U8: u8);
    cast_matrix!(I_EDGES.map(|v| v as u16), U16: u16);
    cast_matrix!(I_EDGES.map(|v| v as u32), U32: u32);
    cast_matrix!(I_EDGES.map(|v| v as u64), U64: u64);
}

#[test]
fn float_as_conversions_saturate_and_map_nan_to_zero() {
    let f32s = [
        0.0f32,
        -0.0,
        0.5,
        -0.5,
        1.9,
        -1.9,
        300.0,
        -300.0,
        1e10,
        -1e10,
        3e38,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE,
    ];
    cast_matrix!(f32s, F32: f32);
    let f64s = [
        0.0f64,
        -2.5,
        1e300,
        -1e300,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        9_007_199_254_740_993.0,
        4_294_967_296.5,
        1e-320,
    ];
    cast_matrix!(f64s, F64: f64);
    // Spot checks against the Rust reference semantics.
    assert_eq!(vm_cast(Num::F32(300.0), NumKind::U8), Num::U8(255));
    assert_eq!(vm_cast(Num::F32(-1.0), NumKind::U32), Num::U32(0));
    assert_eq!(vm_cast(Num::F32(f32::NAN), NumKind::I32), Num::I32(0));
    assert_eq!(vm_cast(Num::F64(f64::NAN), NumKind::U64), Num::U64(0));
    assert_eq!(vm_cast(Num::F64(1e300), NumKind::I64), Num::I64(i64::MAX));
    assert_eq!(vm_cast(Num::F32(-2.9), NumKind::I8), Num::I8(-2));
}

#[test]
fn sign_and_zero_extension_match_native() {
    assert_eq!(vm_cast(Num::I8(-1), NumKind::U32), Num::U32(u32::MAX));
    assert_eq!(vm_cast(Num::I8(-1), NumKind::U64), Num::U64(u64::MAX));
    assert_eq!(vm_cast(Num::U8(255), NumKind::I64), Num::I64(255));
    assert_eq!(vm_cast(Num::I16(-2), NumKind::U16), Num::U16(65534));
    assert_eq!(vm_cast(Num::I64(-1), NumKind::U8), Num::U8(255));
    assert_eq!(
        vm_cast(Num::U32(0x8000_0000), NumKind::I64),
        Num::I64(0x8000_0000)
    );
    assert_eq!(
        vm_cast(Num::I32(i32::MIN), NumKind::I64),
        Num::I64(i64::from(i32::MIN))
    );
}

#[test]
fn narrow_integer_arithmetic_wraps_like_release() {
    let cases: [(i8, i8); 6] = [
        (127, 1),
        (-128, 1),
        (100, 100),
        (-128, -1),
        (7, -3),
        (-7, 3),
    ];
    for (a, b) in cases {
        assert_eq!(
            vm_arith(Num::I8(a), ArithOp::Add, Num::I8(b)),
            Ok(Num::I8(a.wrapping_add(b)))
        );
        assert_eq!(
            vm_arith(Num::I8(a), ArithOp::Sub, Num::I8(b)),
            Ok(Num::I8(a.wrapping_sub(b)))
        );
        assert_eq!(
            vm_arith(Num::I8(a), ArithOp::Mul, Num::I8(b)),
            Ok(Num::I8(a.wrapping_mul(b)))
        );
        match a.checked_div(b) {
            Some(q) => assert_eq!(
                vm_arith(Num::I8(a), ArithOp::Div, Num::I8(b)),
                Ok(Num::I8(q))
            ),
            None => assert_eq!(
                vm_arith(Num::I8(a), ArithOp::Div, Num::I8(b)),
                Err(NumFault::Overflow)
            ),
        }
        match a.checked_rem(b) {
            Some(r) => assert_eq!(
                vm_arith(Num::I8(a), ArithOp::Rem, Num::I8(b)),
                Ok(Num::I8(r))
            ),
            None => assert_eq!(
                vm_arith(Num::I8(a), ArithOp::Rem, Num::I8(b)),
                Err(NumFault::Overflow)
            ),
        }
    }
    let u: [(u16, u16); 4] = [(65535, 1), (0, 1), (300, 300), (40000, 3)];
    for (a, b) in u {
        assert_eq!(
            vm_arith(Num::U16(a), ArithOp::Add, Num::U16(b)),
            Ok(Num::U16(a.wrapping_add(b)))
        );
        assert_eq!(
            vm_arith(Num::U16(a), ArithOp::Sub, Num::U16(b)),
            Ok(Num::U16(a.wrapping_sub(b)))
        );
        assert_eq!(
            vm_arith(Num::U16(a), ArithOp::Mul, Num::U16(b)),
            Ok(Num::U16(a.wrapping_mul(b)))
        );
        assert_eq!(
            vm_arith(Num::U16(a), ArithOp::Div, Num::U16(b)),
            Ok(Num::U16(a / b))
        );
        assert_eq!(
            vm_arith(Num::U16(a), ArithOp::Xor, Num::U16(b)),
            Ok(Num::U16(a ^ b))
        );
    }
}

#[test]
fn wide_integer_arithmetic_matches_native() {
    let vals = [
        0i64,
        1,
        -1,
        i64::MAX,
        i64::MIN,
        0x1234_5678_9abc_def0,
        -987_654_321_012,
    ];
    for a in vals {
        for b in vals {
            let (na, nb) = (Num::I64(a), Num::I64(b));
            assert_eq!(
                vm_arith(na, ArithOp::Add, nb),
                Ok(Num::I64(a.wrapping_add(b)))
            );
            assert_eq!(
                vm_arith(na, ArithOp::Sub, nb),
                Ok(Num::I64(a.wrapping_sub(b)))
            );
            assert_eq!(
                vm_arith(na, ArithOp::Mul, nb),
                Ok(Num::I64(a.wrapping_mul(b)))
            );
            assert_eq!(vm_arith(na, ArithOp::And, nb), Ok(Num::I64(a & b)));
            let expect_div = if b == 0 {
                Err(NumFault::DivideByZero)
            } else {
                a.checked_div(b).map(Num::I64).ok_or(NumFault::Overflow)
            };
            assert_eq!(vm_arith(na, ArithOp::Div, nb), expect_div);
            assert_eq!(na.compare(CmpOp::Lt, nb), Ok(a < b), "{a} < {b}");
            let (ua, ub) = (a as u64, b as u64);
            assert_eq!(
                vm_arith(Num::U64(ua), ArithOp::Mul, Num::U64(ub)),
                Ok(Num::U64(ua.wrapping_mul(ub)))
            );
            assert_eq!(Num::U64(ua).compare(CmpOp::Ge, Num::U64(ub)), Ok(ua >= ub));
        }
    }
}

#[test]
fn shifts_mask_the_amount_like_release() {
    for amount in [0u32, 1, 7, 8, 9, 31, 32, 33, 63, 64, 65, u32::MAX] {
        let rhs = Num::U32(amount);
        assert_eq!(
            vm_arith(Num::I8(-77), ArithOp::Shl, rhs),
            Ok(Num::I8((-77i8).wrapping_shl(amount)))
        );
        assert_eq!(
            vm_arith(Num::I8(-77), ArithOp::Shr, rhs),
            Ok(Num::I8((-77i8).wrapping_shr(amount)))
        );
        assert_eq!(
            vm_arith(Num::U16(0xbeef), ArithOp::Shr, rhs),
            Ok(Num::U16(0xbeefu16.wrapping_shr(amount)))
        );
        assert_eq!(
            vm_arith(Num::I64(-5), ArithOp::Shl, rhs),
            Ok(Num::I64((-5i64).wrapping_shl(amount)))
        );
        assert_eq!(
            vm_arith(Num::U64(u64::MAX), ArithOp::Shr, rhs),
            Ok(Num::U64(u64::MAX.wrapping_shr(amount)))
        );
    }
    // A negative signed amount is reinterpreted as bits, then masked.
    assert_eq!(
        vm_arith(Num::U32(1), ArithOp::Shl, Num::I32(-1)),
        Ok(Num::U32(1u32.wrapping_shl(u32::MAX)))
    );
}

#[test]
fn float_arithmetic_and_comparisons_match_native() {
    let vals = [0.0f32, -0.0, 1.5, -2.25, 1e30, f32::NAN, f32::INFINITY, 3.0];
    for a in vals {
        for b in vals {
            let (na, nb) = (Num::F32(a), Num::F32(b));
            for (op, expect) in [
                (ArithOp::Add, a + b),
                (ArithOp::Sub, a - b),
                (ArithOp::Mul, a * b),
                (ArithOp::Div, a / b),
                (ArithOp::Rem, a % b),
            ] {
                let Ok(Num::F32(got)) = vm_arith(na, op, nb) else {
                    panic!()
                };
                assert_eq!(got.to_bits(), expect.to_bits(), "{a} {op:?} {b}");
            }
            assert_eq!(na.compare(CmpOp::Eq, nb), Ok(a == b));
            assert_eq!(na.compare(CmpOp::Ne, nb), Ok(a != b));
            assert_eq!(na.compare(CmpOp::Lt, nb), Ok(a < b));
            assert_eq!(na.compare(CmpOp::Ge, nb), Ok(a >= b));
            let (da, db) = (f64::from(a), f64::from(b) * 1.000_000_1);
            let Ok(Num::F64(got)) = vm_arith(Num::F64(da), ArithOp::Div, Num::F64(db)) else {
                panic!()
            };
            assert_eq!(got.to_bits(), (da / db).to_bits());
            assert_eq!(Num::F64(da).compare(CmpOp::Le, Num::F64(db)), Ok(da <= db));
        }
    }
    assert_eq!(
        roundtrip(Num::F32(-0.0)).unary(UnaryOp::Neg),
        Ok(Num::F32(0.0))
    );
}

#[test]
fn fixed_uses_its_own_arithmetic() {
    let a = Fixed::from_f32(3.75);
    let b = Fixed::from_f32(-1.5);
    assert_eq!(
        vm_arith(Num::Fixed(a), ArithOp::Add, Num::Fixed(b)),
        Ok(Num::Fixed(a + b))
    );
    assert_eq!(
        vm_arith(Num::Fixed(a), ArithOp::Sub, Num::Fixed(b)),
        Ok(Num::Fixed(a - b))
    );
    assert_eq!(
        vm_arith(Num::Fixed(a), ArithOp::Mul, Num::Fixed(b)),
        Ok(Num::Fixed(a * b))
    );
    assert_eq!(
        vm_arith(Num::Fixed(a), ArithOp::Div, Num::Fixed(b)),
        Ok(Num::Fixed(a / b))
    );
    assert_eq!(
        vm_arith(Num::Fixed(a), ArithOp::Div, Num::Fixed(Fixed::ZERO)),
        Err(NumFault::DivideByZero)
    );
    assert_eq!(
        vm_arith(
            Num::Fixed(Fixed::MAX),
            ArithOp::Add,
            Num::Fixed(Fixed::from_bits(1))
        ),
        Ok(Num::Fixed(Fixed::MIN))
    );
    assert_eq!(Num::Fixed(a).compare(CmpOp::Gt, Num::Fixed(b)), Ok(true));
    assert_eq!(
        vm_cast(Num::I32(7), NumKind::Fixed),
        Num::Fixed(Fixed::from_int(7))
    );
    assert_eq!(vm_cast(Num::Fixed(a), NumKind::I32), Num::I32(a.to_int()));
    assert_eq!(
        vm_cast(Num::F32(0.75), NumKind::Fixed),
        Num::Fixed(Fixed::from_f32(0.75))
    );
    assert_eq!(vm_cast(Num::Fixed(b), NumKind::F32), Num::F32(b.to_f32()));
}

#[test]
fn division_faults_match_native_panics() {
    assert_eq!(
        vm_arith(Num::I32(1), ArithOp::Div, Num::I32(0)),
        Err(NumFault::DivideByZero)
    );
    assert_eq!(
        vm_arith(Num::U64(1), ArithOp::Rem, Num::U64(0)),
        Err(NumFault::DivideByZero)
    );
    assert_eq!(
        vm_arith(Num::I32(i32::MIN), ArithOp::Div, Num::I32(-1)),
        Err(NumFault::Overflow)
    );
    assert_eq!(
        vm_arith(Num::I64(i64::MIN), ArithOp::Rem, Num::I64(-1)),
        Err(NumFault::Overflow)
    );
    // Float division by zero is not a fault.
    assert_eq!(
        vm_arith(Num::F32(1.0), ArithOp::Div, Num::F32(0.0)),
        Ok(Num::F32(f32::INFINITY))
    );
}

#[test]
fn unary_ops_match_native() {
    assert_eq!(
        roundtrip(Num::I8(-128)).unary(UnaryOp::Neg),
        Ok(Num::I8(-128))
    );
    assert_eq!(
        roundtrip(Num::I64(i64::MIN)).unary(UnaryOp::Neg),
        Ok(Num::I64(i64::MIN))
    );
    assert_eq!(
        roundtrip(Num::U8(0x0f)).unary(UnaryOp::Not),
        Ok(Num::U8(0xf0))
    );
    assert_eq!(
        roundtrip(Num::U64(0)).unary(UnaryOp::Not),
        Ok(Num::U64(u64::MAX))
    );
    assert_eq!(Num::U32(1).unary(UnaryOp::Neg), Err(NumFault::Type));
    assert_eq!(Num::F32(1.0).unary(UnaryOp::Not), Err(NumFault::Type));
}

#[test]
fn non_numeric_slots_are_rejected() {
    assert_eq!(Num::read(NumKind::I32, &[Val::NONE]), Err(NumFault::Type));
    assert_eq!(
        Num::read(NumKind::U64, &[Val::word(1)]),
        Err(NumFault::Type),
        "a two-slot kind needs both slots"
    );
    assert_eq!(
        Num::read(NumKind::I32, &[Val::string_slot(3)]),
        Err(NumFault::Type)
    );
}
