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
mod tests {
    use alloc::format;

    use super::*;
    use crate::types::Fixed;

    #[derive(Debug)]
    #[allow(dead_code)]
    struct Body {
        x: Fixed,
        n: i32,
        s: &'static str,
    }

    struct Padded(i32);

    impl Display for Padded {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            Display::fmt(&self.0, f)
        }
    }

    const LEFT: u32 = 1;
    const CENTER: u32 = 2;
    const RIGHT: u32 = 3;
    const PLUS: u32 = 1 << 2;
    const ALT: u32 = 1 << 3;
    const ZERO: u32 = 1 << 4;
    const DEBUG: u32 = 1 << 5;
    const NONE: u32 = u32::MAX;

    fn dbg(v: &dyn Debug, fill: char, flags: u32, w: u32, p: u32) -> String {
        format_spec(FmtValue::Debug(v), fill, flags | DEBUG, w, p).unwrap()
    }

    fn disp(v: &dyn Display, fill: char, flags: u32, w: u32, p: u32) -> String {
        format_spec(FmtValue::Display(v), fill, flags, w, p).unwrap()
    }

    #[test]
    fn options_reach_the_native_impl() {
        let x = Fixed::from_ratio(5, 2);
        let body = Body { x, n: -7, s: "hi" };
        assert_eq!(dbg(&x, ' ', 0, NONE, NONE), format!("{x:?}"));
        assert_eq!(dbg(&x, ' ', RIGHT, 12, NONE), format!("{x:>12?}"));
        assert_eq!(disp(&x, ' ', RIGHT, 8, 2), format!("{x:>8.2}"));
        assert_eq!(dbg(&body, ' ', 0, NONE, NONE), format!("{body:?}"));
        assert_eq!(dbg(&body, ' ', ALT, NONE, NONE), format!("{body:#?}"));
        // Derived Debug passes the options on to every field.
        assert_eq!(dbg(&body, ' ', 0, 5, NONE), format!("{body:5?}"));
        assert_eq!(dbg(&body, '*', CENTER, 5, NONE), format!("{body:*^5?}"));
        assert_eq!(
            dbg(&body, ' ', PLUS | ZERO, 4, NONE),
            format!("{body:+04?}")
        );
        assert_eq!(dbg(&body, 'é', LEFT | ALT, 6, 1), format!("{body:é<#6.1?}"));
        let p = Padded(42);
        assert_eq!(disp(&p, '-', RIGHT, 6, NONE), format!("{p:->6}"));
        assert_eq!(disp(&p, '-', LEFT, 6, NONE), format!("{p:-<6}"));
        assert_eq!(disp(&p, ' ', PLUS | ZERO, 6, NONE), format!("{p:+06}"));
        // A fill that also occurs in the text stays where the impl wrote it.
        let s = Padded(-1);
        assert_eq!(disp(&s, '-', CENTER, 7, NONE), format!("{s:-^7}"));
    }

    #[test]
    fn the_same_value_keeps_its_trait_and_formatter_flags() {
        struct Label;
        impl Debug for Label {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.pad(if f.alternate() { "DETAIL" } else { "debug" })
            }
        }
        impl Display for Label {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.pad(if f.alternate() { "LONG" } else { "short" })
            }
        }

        assert_eq!(
            dbg(&Label, '界', CENTER | ALT, 8, 3),
            format!("{Label:界^#8.3?}")
        );
        assert_eq!(
            disp(&Label, '界', CENTER | ALT, 8, 3),
            format!("{Label:界^#8.3}")
        );
        assert_eq!(dbg(&Label, ' ', LEFT, 7, NONE), format!("{Label:<7?}"));
        assert_eq!(disp(&Label, ' ', RIGHT, 7, NONE), format!("{Label:>7}"));
        let flags = PLUS | ALT | ZERO;
        assert_eq!(dbg(&-42, ' ', flags, 9, 2), format!("{:+#09.2?}", -42));
        assert_eq!(disp(&42, ' ', flags, 9, 2), format!("{:+#09.2}", 42));
    }

    #[test]
    fn invalid_specs_are_rejected() {
        let x = Fixed::ONE;
        assert!(format_spec(FmtValue::Debug(&x), ' ', 0, NONE, NONE).is_none());
        assert!(format_spec(FmtValue::Display(&x), ' ', DEBUG, NONE, NONE).is_none());
        assert!(format_spec(FmtValue::Display(&x), ' ', 1 << 8, NONE, NONE).is_none());
        assert!(format_spec(FmtValue::Display(&x), ' ', 0, 70_000, NONE).is_none());
    }
}
