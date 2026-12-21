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
#[path = "../../tests/unit/lang/fmt.rs"]
mod tests;
