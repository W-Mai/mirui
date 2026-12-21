use super::*;
use alloc::format;

fn spec(fill: char, flags: u32, width: Option<u32>, precision: Option<u32>) -> Spec {
    Spec::decode(
        fill as u32,
        flags,
        width.unwrap_or(u32::MAX),
        precision.unwrap_or(u32::MAX),
    )
    .expect("spec")
}

const LEFT: u32 = 1;
const CENTER: u32 = 2;
const RIGHT: u32 = 3;
const PLUS: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
const ZERO: u32 = 1 << 4;
const DEBUG: u32 = 1 << 5;
const HEX: u32 = 2 << 5;
const UPPER_HEX: u32 = 3 << 5;
const BIN: u32 = 4 << 5;
const OCT: u32 = 5 << 5;
const EXP: u32 = 6 << 5;
const UPPER_EXP: u32 = 7 << 5;

/// `fmt::<ty>` of `$v` with `($fill, $flags, $w, $p)` against native
/// `format!` of the literal spec `$lit`.
macro_rules! case {
    ($f:expr, $v:expr, [$($piece:literal),*], $fill:expr, $flags:expr, $w:expr, $p:expr) => {{
        let mut out = String::new();
        let lit = concat!("{:", $($piece,)* "}");
        assert!($f(&mut out, $v, &spec($fill, $flags, $w, $p)), "{}", lit);
        assert_eq!(out, format!(concat!("{:", $($piece,)* "}"), $v), "{} of {:?}", lit, $v);
    }};
}

/// Every combination of fill/alignment, sign, `#`, `0`, width and
/// precision for one numeric value and one trait.
macro_rules! all_specs {
    ($f:ident, $v:expr, $k:literal, $kind:expr) => {{
        all_specs!(@align $f, $v, $k, $kind, "", 0, ' ');
        all_specs!(@align $f, $v, $k, $kind, "<", LEFT, ' ');
        all_specs!(@align $f, $v, $k, $kind, "^", CENTER, ' ');
        all_specs!(@align $f, $v, $k, $kind, ">", RIGHT, ' ');
        all_specs!(@align $f, $v, $k, $kind, "*<", LEFT, '*');
        all_specs!(@align $f, $v, $k, $kind, "é^", CENTER, 'é');
        all_specs!(@align $f, $v, $k, $kind, "->", RIGHT, '-');
    }};
    (@align $f:ident, $v:expr, $k:literal, $kind:expr, $a:literal, $af:expr, $fill:expr) => {{
        all_specs!(@sign $f, $v, $k, $kind, $a, $af, $fill, "", 0);
        all_specs!(@sign $f, $v, $k, $kind, $a, $af, $fill, "+", PLUS);
        all_specs!(@sign $f, $v, $k, $kind, $a, $af, $fill, "#", ALT);
        all_specs!(@sign $f, $v, $k, $kind, $a, $af, $fill, "+#", PLUS | ALT);
    }};
    (@sign $f:ident, $v:expr, $k:literal, $kind:expr, $a:literal, $af:expr, $fill:expr, $sg:literal, $sf:expr) => {{
        let flags = $kind | $af | $sf;
        case!($f, $v, [$a, $sg, $k], $fill, flags, None, None);
        case!($f, $v, [$a, $sg, "12", $k], $fill, flags, Some(12), None);
        case!($f, $v, [$a, $sg, "1", $k], $fill, flags, Some(1), None);
        case!($f, $v, [$a, $sg, ".3", $k], $fill, flags, None, Some(3));
        case!($f, $v, [$a, $sg, ".0", $k], $fill, flags, None, Some(0));
        case!($f, $v, [$a, $sg, "12.3", $k], $fill, flags, Some(12), Some(3));
        case!($f, $v, [$a, $sg, "012", $k], $fill, flags | ZERO, Some(12), None);
        case!($f, $v, [$a, $sg, "012.2", $k], $fill, flags | ZERO, Some(12), Some(2));
        case!($f, $v, [$a, $sg, "0", $k], $fill, flags | ZERO, None, None);
    }};
}

type Fmt<T> = fn(&mut String, T, &Spec) -> bool;

fn int_kinds<T>(v: T)
where
    T: Display + Debug + LowerHex + UpperHex + Binary + Octal + LowerExp + UpperExp + Copy,
{
    let f: Fmt<T> = int;
    all_specs!(f, v, "", 0);
    all_specs!(f, v, "?", DEBUG);
    all_specs!(f, v, "x", HEX);
    all_specs!(f, v, "X", UPPER_HEX);
    all_specs!(f, v, "b", BIN);
    all_specs!(f, v, "o", OCT);
    all_specs!(f, v, "e", EXP);
    all_specs!(f, v, "E", UPPER_EXP);
}

fn float_kinds<T: Display + Debug + LowerExp + UpperExp + Copy>(v: T) {
    let f: Fmt<T> = float;
    all_specs!(f, v, "", 0);
    all_specs!(f, v, "?", DEBUG);
    all_specs!(f, v, "e", EXP);
    all_specs!(f, v, "E", UPPER_EXP);
}

fn text_kinds<T: Display + Debug + Copy>(f: Fmt<T>, v: T) {
    all_specs!(f, v, "", 0);
    all_specs!(f, v, "?", DEBUG);
}

#[test]
fn integers_match_core_for_every_spec() {
    for v in [0i32, 7, -5, 255, i32::MIN, i32::MAX, 1_234_500] {
        int_kinds(v);
    }
    for v in [0u32, 7, 255, u32::MAX, 1_000_000] {
        int_kinds(v);
    }
    for v in [0i64, -1, i64::MIN, i64::MAX, 1 << 40] {
        int_kinds(v);
    }
    for v in [0u64, u64::MAX, 12_345_678_901] {
        int_kinds(v);
    }
    for v in [-1i8, i8::MIN, 9] {
        int_kinds(v);
    }
    for v in [-1i16, i16::MIN] {
        int_kinds(v);
    }
}

#[test]
fn floats_match_core_for_every_spec() {
    for v in [
        0.0f32,
        -0.0,
        1.5,
        -2.25,
        1e20,
        1.0e-7,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
    ] {
        float_kinds(v);
    }
    for v in [
        0.0f64,
        -0.0,
        2.5,
        -1234.5678,
        1e300,
        5e-324,
        f64::NAN,
        f64::NEG_INFINITY,
    ] {
        float_kinds(v);
    }
}

#[test]
fn text_values_match_core_for_every_spec() {
    for v in ["", "ab", "héllo wörld", "tab\tquote\"", "日本"] {
        text_kinds(str, v);
    }
    for v in ['x', 'é', '\n', '\'', '日'] {
        text_kinds(char, v);
    }
    for v in [true, false] {
        text_kinds(bool, v);
    }
}

#[test]
fn fixed_matches_core_for_every_spec() {
    for v in [
        Fixed::from_f32(2.5),
        Fixed::from_f32(-1.25),
        Fixed::ZERO,
        Fixed::from_bits(-1),
        Fixed::from_bits(i32::MIN),
        Fixed::from_bits(i32::MAX),
    ] {
        all_specs!(fixed, v, "", 0);
        case!(fixed, v, ["?"], ' ', DEBUG, None, None);
        case!(fixed, v, ["+08?"], ' ', DEBUG | PLUS | ZERO, Some(8), None);
    }
}

#[test]
fn unsupported_kinds_and_counts_are_rejected() {
    let mut out = String::new();
    assert!(!float(&mut out, 1.0f32, &spec(' ', HEX, None, None)));
    assert!(!str(&mut out, "a", &spec(' ', EXP, None, None)));
    assert!(!fixed(&mut out, Fixed::ONE, &spec(' ', HEX, None, None)));
    assert!(Spec::decode(' ' as u32, 0, 65_536, u32::MAX).is_none());
    assert!(Spec::decode(' ' as u32, 0, u32::MAX, 65_536).is_none());
    assert!(Spec::decode(0xD800, 0, u32::MAX, u32::MAX).is_none());
    assert!(Spec::decode(' ' as u32, 1 << 8, u32::MAX, u32::MAX).is_none());
    assert!(out.is_empty());
}
