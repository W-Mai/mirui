//! `Debug` / `Display` of described types with a runtime format spec.
//!
//! A dynamic module formats a described value with the options of its
//! placeholder (`{:>8.2}`, `{:#?}`, ...), and the native impl must see
//! exactly those options: it may pad, honor precision, or ignore them.
//! Every combination of alignment, `+`, `#`, `0`, width and precision is a
//! literal format string below, so `core` hands the impl a `Formatter`
//! with the same options native code would. The fill character is the one
//! option a literal cannot carry: with a fill other than a space, the value
//! is rendered twice with two private-use fills, and every position where
//! the renderings differ is a fill position.
//!
//! The arguments use the layout of the language `fmt::<ty>` intrinsics:
//! `flags` bits 0–1 alignment (0 none, 1 `<`, 2 `^`, 3 `>`), bit 2 `+`,
//! bit 3 `#`, bit 4 `0`, bits 5–7 kind (0 display, 1 `?`); `width` and
//! `precision` are `u32::MAX` when absent.

use alloc::string::String;
use core::fmt::{Debug, Display, Write};

/// `core::fmt` rejects a width or precision above this.
const MAX_COUNT: u32 = u16::MAX as u32;

/// The value and the trait it is formatted with.
#[derive(Clone, Copy)]
pub enum FmtValue<'a> {
    Debug(&'a dyn Debug),
    Display(&'a dyn Display),
}

// The two traits receive the same formatter options. Dispatch at the value
// instead of emitting a second copy of every literal format string.
impl Display for FmtValue<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::Debug(value) => Debug::fmt(value, f),
            Self::Display(value) => Display::fmt(value, f),
        }
    }
}

/// The receiver type has already been erased into a formatting trait object.
/// Keep the remaining slot decoding and string write shared by all receivers.
#[inline(never)]
pub fn write_formatted<A: super::NativeAbi>(
    value: FmtValue<'_>,
    cx: &mut A::Cx<'_>,
    spec: &[A::Slot],
    base: usize,
    out: &mut [A::Slot],
) -> Result<(), A::Trap> {
    use super::{ApiValue, NativeTrap};
    super::__check_slots!(A, spec => 4, out => 1);
    let fill = char::read::<A>(cx, spec, base)?;
    let flags = u32::read::<A>(cx, &spec[1..], base + 1)?;
    let width = u32::read::<A>(cx, &spec[2..], base + 2)?;
    let precision = u32::read::<A>(cx, &spec[3..], base + 3)?;
    let text = format_spec(value, fill, flags, width, precision)
        .ok_or_else(|| A::trap(NativeTrap::BadSlot(base + 1)))?;
    text.write::<A>(cx, out)
}

#[derive(Clone, Copy)]
struct Opts {
    plus: bool,
    alt: bool,
    zero: bool,
    width: Option<usize>,
    precision: Option<usize>,
}

/// `write!` of `$v` with the literal prefix `$a` (fill and alignment)
/// plus every combination of the remaining options.
macro_rules! render {
    ($out:expr, $v:expr, $o:expr, $a:literal) => {{
        let (out, v, o): (&mut String, _, Opts) = ($out, $v, $o);
        match (o.plus, o.alt, o.zero, o.width, o.precision) {
            (false, false, false, None, None) => write!(out, concat!("{:", $a, "}"), v),
            (false, false, false, None, Some(p)) => {
                write!(out, concat!("{:", $a, ".p$}"), v, p = p)
            }
            (false, false, false, Some(w), None) => {
                write!(out, concat!("{:", $a, "w$}"), v, w = w)
            }
            (false, false, false, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "w$.p$}"), v, w = w, p = p)
            }
            (false, false, true, None, None) => write!(out, concat!("{:", $a, "0}"), v),
            (false, false, true, None, Some(p)) => {
                write!(out, concat!("{:", $a, "0.p$}"), v, p = p)
            }
            (false, false, true, Some(w), None) => {
                write!(out, concat!("{:", $a, "0w$}"), v, w = w)
            }
            (false, false, true, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "0w$.p$}"), v, w = w, p = p)
            }
            (true, false, false, None, None) => write!(out, concat!("{:", $a, "+}"), v),
            (true, false, false, None, Some(p)) => {
                write!(out, concat!("{:", $a, "+.p$}"), v, p = p)
            }
            (true, false, false, Some(w), None) => {
                write!(out, concat!("{:", $a, "+w$}"), v, w = w)
            }
            (true, false, false, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "+w$.p$}"), v, w = w, p = p)
            }
            (true, false, true, None, None) => write!(out, concat!("{:", $a, "+0}"), v),
            (true, false, true, None, Some(p)) => {
                write!(out, concat!("{:", $a, "+0.p$}"), v, p = p)
            }
            (true, false, true, Some(w), None) => {
                write!(out, concat!("{:", $a, "+0w$}"), v, w = w)
            }
            (true, false, true, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "+0w$.p$}"), v, w = w, p = p)
            }
            (false, true, false, None, None) => write!(out, concat!("{:", $a, "#}"), v),
            (false, true, false, None, Some(p)) => {
                write!(out, concat!("{:", $a, "#.p$}"), v, p = p)
            }
            (false, true, false, Some(w), None) => {
                write!(out, concat!("{:", $a, "#w$}"), v, w = w)
            }
            (false, true, false, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "#w$.p$}"), v, w = w, p = p)
            }
            (false, true, true, None, None) => write!(out, concat!("{:", $a, "#0}"), v),
            (false, true, true, None, Some(p)) => {
                write!(out, concat!("{:", $a, "#0.p$}"), v, p = p)
            }
            (false, true, true, Some(w), None) => {
                write!(out, concat!("{:", $a, "#0w$}"), v, w = w)
            }
            (false, true, true, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "#0w$.p$}"), v, w = w, p = p)
            }
            (true, true, false, None, None) => write!(out, concat!("{:", $a, "+#}"), v),
            (true, true, false, None, Some(p)) => {
                write!(out, concat!("{:", $a, "+#.p$}"), v, p = p)
            }
            (true, true, false, Some(w), None) => {
                write!(out, concat!("{:", $a, "+#w$}"), v, w = w)
            }
            (true, true, false, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "+#w$.p$}"), v, w = w, p = p)
            }
            (true, true, true, None, None) => write!(out, concat!("{:", $a, "+#0}"), v),
            (true, true, true, None, Some(p)) => {
                write!(out, concat!("{:", $a, "+#0.p$}"), v, p = p)
            }
            (true, true, true, Some(w), None) => {
                write!(out, concat!("{:", $a, "+#0w$}"), v, w = w)
            }
            (true, true, true, Some(w), Some(p)) => {
                write!(out, concat!("{:", $a, "+#0w$.p$}"), v, w = w, p = p)
            }
        }
    }};
}

/// Alignment and fill: 0 none; 1–3 `<` `^` `>` with a space; 4–6 with
/// U+F8FE; 7–9 with U+F8FF (the two private-use comparison fills).
fn write_with(out: &mut String, v: FmtValue<'_>, o: Opts, prefix: u8) -> core::fmt::Result {
    match prefix {
        0 => render!(out, v, o, ""),
        1 => render!(out, v, o, "<"),
        2 => render!(out, v, o, "^"),
        3 => render!(out, v, o, ">"),
        4 => render!(out, v, o, "\u{F8FE}<"),
        5 => render!(out, v, o, "\u{F8FE}^"),
        6 => render!(out, v, o, "\u{F8FE}>"),
        7 => render!(out, v, o, "\u{F8FF}<"),
        8 => render!(out, v, o, "\u{F8FF}^"),
        _ => render!(out, v, o, "\u{F8FF}>"),
    }
}

/// Formats `v` as native `format!` would with the placeholder options
/// `fill` / `flags` / `width` / `precision`. `None` for options native
/// code cannot express, a kind other than the value's trait, or an impl
/// that returns an error.
fn format_spec(
    v: FmtValue<'_>,
    fill: char,
    flags: u32,
    width: u32,
    precision: u32,
) -> Option<String> {
    let count = |n: u32| match n {
        u32::MAX => Some(None),
        n if n <= MAX_COUNT => Some(Some(n as usize)),
        _ => None,
    };
    let kind = flags >> 5 & 7;
    let kind_ok = match v {
        FmtValue::Debug(_) => kind == 1,
        FmtValue::Display(_) => kind == 0,
    };
    if flags >> 8 != 0 || !kind_ok {
        return None;
    }
    let o = Opts {
        plus: flags & 1 << 2 != 0,
        alt: flags & 1 << 3 != 0,
        zero: flags & 1 << 4 != 0,
        width: count(width)?,
        precision: count(precision)?,
    };
    let align = (flags & 3) as u8;
    let mut out = String::new();
    if align == 0 || fill == ' ' {
        write_with(&mut out, v, o, align).ok()?;
        return Some(out);
    }
    let mut b = String::new();
    write_with(&mut out, v, o, align + 3).ok()?;
    write_with(&mut b, v, o, align + 6).ok()?;
    if out.chars().count() != b.chars().count() {
        return None;
    }
    Some(
        out.chars()
            .zip(b.chars())
            .map(|(x, y)| if x == y { x } else { fill })
            .collect(),
    )
}

#[cfg(test)]
#[path = "../../tests/unit/api/fmt.rs"]
mod tests;
