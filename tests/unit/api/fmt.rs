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
