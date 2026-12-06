//! `fmt::<type>` intrinsics: one placeholder of `format!` / `write!`.
//!
//! The text comes from `core::fmt` itself. Every combination of `+`, `#`,
//! `0`, width and precision is a literal format string below, so `core`
//! applies them exactly as in native code. Only the fill character and the
//! alignment are runtime values a literal cannot carry: the value is
//! formatted without a width and padded here the way `Formatter::pad`
//! does. With the `0` flag a number is padded by `core` (sign-aware, fill
//! and alignment ignored), and `Debug` of `str` / `char` ignores the width,
//! as in `core`.

use alloc::string::String;
use core::fmt::{
    self, Binary, Debug, Display, LowerExp, LowerHex, Octal, UpperExp, UpperHex, Write,
};

use mirui::types::Fixed;

/// One placeholder's options, decoded from the intrinsic's arguments.
pub(super) struct Spec {
    fill: char,
    align: Align,
    plus: bool,
    alt: bool,
    zero: bool,
    kind: Kind,
    width: Option<usize>,
    precision: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Unknown,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Display,
    Debug,
    LowerHex,
    UpperHex,
    Binary,
    Octal,
    LowerExp,
    UpperExp,
}

/// `core::fmt` rejects a width or precision above this (it panics).
const MAX_COUNT: u32 = u16::MAX as u32;

impl Spec {
    /// `flags`: bits 0–1 alignment (0 none, 1 `<`, 2 `^`, 3 `>`), bit 2 `+`,
    /// bit 3 `#`, bit 4 `0`, bits 5–7 kind (0 display, 1 `?`, 2 `x`, 3 `X`,
    /// 4 `b`, 5 `o`, 6 `e`, 7 `E`). `width` / `precision` are `u32::MAX`
    /// when absent. `None` for a value native code cannot express.
    pub(super) fn decode(fill: u32, flags: u32, width: u32, precision: u32) -> Option<Self> {
        let count = |n: u32| match n {
            u32::MAX => Some(None),
            n if n <= MAX_COUNT => Some(Some(n as usize)),
            _ => None,
        };
        if flags >> 8 != 0 {
            return None;
        }
        Some(Self {
            fill: char::from_u32(fill)?,
            align: match flags & 3 {
                0 => Align::Unknown,
                1 => Align::Left,
                2 => Align::Center,
                _ => Align::Right,
            },
            plus: flags & 1 << 2 != 0,
            alt: flags & 1 << 3 != 0,
            zero: flags & 1 << 4 != 0,
            kind: match flags >> 5 & 7 {
                0 => Kind::Display,
                1 => Kind::Debug,
                2 => Kind::LowerHex,
                3 => Kind::UpperHex,
                4 => Kind::Binary,
                5 => Kind::Octal,
                6 => Kind::LowerExp,
                _ => Kind::UpperExp,
            },
            width: count(width)?,
            precision: count(precision)?,
        })
    }

    /// Width `core` pads to with zeros, when the `0` flag applies.
    fn zero_width(&self) -> Option<usize> {
        if self.zero { self.width } else { None }
    }
}

/// `write!` of `$v` with the `+`, `#`, `0`-width and precision options of
/// `$s` and the trait suffix `$k` (`""`, `"?"`, `"x"`, ...).
macro_rules! render {
    ($out:expr, $v:expr, $s:expr, $zw:expr, $k:literal) => {{
        let (out, v, s, zw): (&mut String, _, &Spec, Option<usize>) = ($out, $v, $s, $zw);
        match (s.plus, s.alt, zw, s.precision) {
            (false, false, None, None) => write!(out, concat!("{:", $k, "}"), v),
            (false, false, None, Some(p)) => write!(out, concat!("{:.p$", $k, "}"), v, p = p),
            (false, false, Some(w), None) => write!(out, concat!("{:0w$", $k, "}"), v, w = w),
            (false, false, Some(w), Some(p)) => {
                write!(out, concat!("{:0w$.p$", $k, "}"), v, w = w, p = p)
            }
            (true, false, None, None) => write!(out, concat!("{:+", $k, "}"), v),
            (true, false, None, Some(p)) => write!(out, concat!("{:+.p$", $k, "}"), v, p = p),
            (true, false, Some(w), None) => write!(out, concat!("{:+0w$", $k, "}"), v, w = w),
            (true, false, Some(w), Some(p)) => {
                write!(out, concat!("{:+0w$.p$", $k, "}"), v, w = w, p = p)
            }
            (false, true, None, None) => write!(out, concat!("{:#", $k, "}"), v),
            (false, true, None, Some(p)) => write!(out, concat!("{:#.p$", $k, "}"), v, p = p),
            (false, true, Some(w), None) => write!(out, concat!("{:#0w$", $k, "}"), v, w = w),
            (false, true, Some(w), Some(p)) => {
                write!(out, concat!("{:#0w$.p$", $k, "}"), v, w = w, p = p)
            }
            (true, true, None, None) => write!(out, concat!("{:+#", $k, "}"), v),
            (true, true, None, Some(p)) => write!(out, concat!("{:+#.p$", $k, "}"), v, p = p),
            (true, true, Some(w), None) => write!(out, concat!("{:+#0w$", $k, "}"), v, w = w),
            (true, true, Some(w), Some(p)) => {
                write!(out, concat!("{:+#0w$.p$", $k, "}"), v, w = w, p = p)
            }
        }
    }};
}

/// Pad `out[start..]` to the spec's width with its fill, the way
/// `Formatter::pad` does; `default` applies when no alignment was given.
fn pad(out: &mut String, start: usize, s: &Spec, default: Align) {
    let Some(width) = s.width else {
        return;
    };
    let len = out[start..].chars().count();
    if len >= width {
        return;
    }
    let padding = width - len;
    let align = if s.align == Align::Unknown {
        default
    } else {
        s.align
    };
    let (before, after) = match align {
        Align::Left => (0, padding),
        Align::Right => (padding, 0),
        _ => (padding / 2, padding.div_ceil(2)),
    };
    let tail = out.split_off(start);
    out.extend(core::iter::repeat_n(s.fill, before));
    out.push_str(&tail);
    out.extend(core::iter::repeat_n(s.fill, after));
}

/// A number: `core` pads it with zeros, else it is padded to the right.
fn number(
    out: &mut String,
    s: &Spec,
    write: impl FnOnce(&mut String, Option<usize>) -> fmt::Result,
) -> bool {
    let start = out.len();
    let zero = s.zero_width();
    if write(out, zero).is_err() {
        return false;
    }
    if zero.is_none() {
        pad(out, start, s, Align::Right);
    }
    true
}

/// Integers support every kind.
pub(super) fn int<T>(out: &mut String, v: T, s: &Spec) -> bool
where
    T: Display + Debug + LowerHex + UpperHex + Binary + Octal + LowerExp + UpperExp + Copy,
{
    number(out, s, |out, zw| match s.kind {
        Kind::Display => render!(out, v, s, zw, ""),
        Kind::Debug => render!(out, v, s, zw, "?"),
        Kind::LowerHex => render!(out, v, s, zw, "x"),
        Kind::UpperHex => render!(out, v, s, zw, "X"),
        Kind::Binary => render!(out, v, s, zw, "b"),
        Kind::Octal => render!(out, v, s, zw, "o"),
        Kind::LowerExp => render!(out, v, s, zw, "e"),
        Kind::UpperExp => render!(out, v, s, zw, "E"),
    })
}

/// Floats: display, debug and the exponent forms.
pub(super) fn float<T>(out: &mut String, v: T, s: &Spec) -> bool
where
    T: Display + Debug + LowerExp + UpperExp + Copy,
{
    if !matches!(
        s.kind,
        Kind::Display | Kind::Debug | Kind::LowerExp | Kind::UpperExp
    ) {
        return false;
    }
    number(out, s, |out, zw| match s.kind {
        Kind::Display => render!(out, v, s, zw, ""),
        Kind::Debug => render!(out, v, s, zw, "?"),
        Kind::LowerExp => render!(out, v, s, zw, "e"),
        _ => render!(out, v, s, zw, "E"),
    })
}

/// `str`, `char` and `bool`: the `0` flag does not apply; `Debug` of `str`
/// and `char` ignores the width.
fn text<T: Display + Debug + Copy>(out: &mut String, v: T, s: &Spec, debug_pads: bool) -> bool {
    let start = out.len();
    let written = match s.kind {
        Kind::Display => render!(out, v, s, None, ""),
        Kind::Debug => render!(out, v, s, None, "?"),
        _ => return false,
    };
    if written.is_err() {
        return false;
    }
    if s.kind == Kind::Display || debug_pads {
        pad(out, start, s, Align::Left);
    }
    true
}

pub(super) fn str(out: &mut String, v: &str, s: &Spec) -> bool {
    text(out, v, s, false)
}

pub(super) fn char(out: &mut String, v: char, s: &Spec) -> bool {
    text(out, v, s, false)
}

pub(super) fn bool(out: &mut String, v: bool, s: &Spec) -> bool {
    text(out, v, s, true)
}

/// `Fixed`: `Display` honors the options as a number does; `Debug` writes
/// its text without consulting them, as the native impls do.
pub(super) fn fixed(out: &mut String, v: Fixed, s: &Spec) -> bool {
    match s.kind {
        Kind::Display => number(out, s, |out, zw| render!(out, v, s, zw, "")),
        Kind::Debug => write!(out, "{v:?}").is_ok(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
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
}
