//! The language prelude, written in the dynamic-module language itself.
//!
//! It defines `Ordering`, the derivable traits, and the inherent methods and
//! constants of primitive types. Functions marked `#[intrinsic]` have their
//! bodies supplied by the code generator (string and float maths, formatting);
//! everything else is ordinary code compiled like user code, so integer helpers
//! such as `checked_add` or `pow` follow native semantics by construction.

use std::fmt::Write;

const SIGNED: &[(&str, u32, &str, &str)] = &[
    ("i8", 8, "-128", "127"),
    ("i16", 16, "-32768", "32767"),
    ("i32", 32, "-2147483648", "2147483647"),
    ("i64", 64, "-9223372036854775808", "9223372036854775807"),
    ("isize", 32, "-2147483648", "2147483647"),
];

const UNSIGNED: &[(&str, u32, &str)] = &[
    ("u8", 8, "255"),
    ("u16", 16, "65535"),
    ("u32", 32, "4294967295"),
    ("u64", 64, "18446744073709551615"),
    ("usize", 32, "4294967295"),
];

const TRAITS: &str = r#"
#[lang = "Ordering"]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ordering { Less = -1, Equal = 0, Greater = 1 }

impl Ordering {
    pub const fn reverse(self) -> Ordering {
        match self { Ordering::Less => Ordering::Greater, Ordering::Equal => Ordering::Equal, Ordering::Greater => Ordering::Less }
    }
    pub const fn then(self, other: Ordering) -> Ordering {
        match self { Ordering::Equal => other, _ => self }
    }
    pub const fn is_eq(self) -> bool { match self { Ordering::Equal => true, _ => false } }
    pub const fn is_ne(self) -> bool { match self { Ordering::Equal => false, _ => true } }
    pub const fn is_lt(self) -> bool { match self { Ordering::Less => true, _ => false } }
    pub const fn is_gt(self) -> bool { match self { Ordering::Greater => true, _ => false } }
    pub const fn is_le(self) -> bool { match self { Ordering::Greater => false, _ => true } }
    pub const fn is_ge(self) -> bool { match self { Ordering::Less => false, _ => true } }
}

impl PartialOrd for Ordering {
    fn partial_cmp(&self, other: &Ordering) -> Option<Ordering> { (*self as i8).partial_cmp(&(*other as i8)) }
}
impl Ord for Ordering {
    fn cmp(&self, other: &Ordering) -> Ordering { (*self as i8).cmp(&(*other as i8)) }
}

#[lang = "Clone"] pub trait Clone { fn clone(&self) -> Self; }
#[lang = "Copy"] pub trait Copy: Clone {}
#[lang = "Eq"] pub trait Eq: PartialEq {}
#[lang = "Hash"] pub trait Hash {}
#[lang = "PartialEq"]
pub trait PartialEq {
    fn eq(&self, other: &Self) -> bool;
    fn ne(&self, other: &Self) -> bool { !self.eq(other) }
}
#[lang = "PartialOrd"]
pub trait PartialOrd: PartialEq {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering>;
    fn lt(&self, other: &Self) -> bool { match self.partial_cmp(other) { Some(Ordering::Less) => true, _ => false } }
    fn le(&self, other: &Self) -> bool { match self.partial_cmp(other) { Some(Ordering::Less) | Some(Ordering::Equal) => true, _ => false } }
    fn gt(&self, other: &Self) -> bool { match self.partial_cmp(other) { Some(Ordering::Greater) => true, _ => false } }
    fn ge(&self, other: &Self) -> bool { match self.partial_cmp(other) { Some(Ordering::Greater) | Some(Ordering::Equal) => true, _ => false } }
}
#[lang = "Ord"]
pub trait Ord: Eq + PartialOrd {
    fn cmp(&self, other: &Self) -> Ordering;
    fn max(self, other: Self) -> Self { match self.cmp(&other) { Ordering::Greater => self, _ => other } }
    fn min(self, other: Self) -> Self { match self.cmp(&other) { Ordering::Greater => other, _ => self } }
    fn clamp(self, min: Self, max: Self) -> Self {
        assert!(min <= max);
        if self < min { min } else if self > max { max } else { self }
    }
}
#[lang = "Default"] pub trait Default { fn default() -> Self; }
#[lang = "Debug"]
pub trait Debug {
    fn fmt_debug(&self, out: &mut String) {
        let mut f = Formatter::__new(' ', 1 << 5, 4294967295, 4294967295);
        let _ = Debug::fmt(self, &mut f);
        out.push_str(&f.buf);
    }
    fn fmt(&self, f: &mut Formatter) -> Result<(), FmtError> {
        self.fmt_debug(&mut f.buf);
        Ok(())
    }
}
#[lang = "Display"]
pub trait Display { fn fmt(&self, f: &mut Formatter) -> Result<(), FmtError>; }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FmtError;
pub type __FmtResult = Result<(), FmtError>;
/// What a `Debug` / `Display` impl writes into, with the placeholder's
/// options (`flags` as the formatting intrinsics take them).
pub struct Formatter { buf: String, fill: char, flags: u32, width: u32, precision: u32 }
impl Formatter {
    pub fn __new(fill: char, flags: u32, width: u32, precision: u32) -> Formatter {
        Formatter { buf: String::new(), fill: fill, flags: flags, width: width, precision: precision }
    }
    pub fn __take(&mut self) -> String { let s = self.buf.clone(); self.buf.clear(); s }
    pub fn width(&self) -> Option<usize> { if self.width == 4294967295 { None } else { Some(self.width as usize) } }
    pub fn precision(&self) -> Option<usize> { if self.precision == 4294967295 { None } else { Some(self.precision as usize) } }
    pub fn fill(&self) -> char { self.fill }
    pub fn alternate(&self) -> bool { self.flags & 8 != 0 }
    pub fn sign_plus(&self) -> bool { self.flags & 4 != 0 }
    pub fn sign_minus(&self) -> bool { false }
    pub fn sign_aware_zero_pad(&self) -> bool { self.flags & 16 != 0 }
    pub fn write_str(&mut self, s: &str) -> Result<(), FmtError> { self.buf.push_str(s); Ok(()) }
    pub fn write_char(&mut self, c: char) -> Result<(), FmtError> { self.buf.push(c); Ok(()) }
    /// `s` truncated to the precision and padded to the width.
    pub fn pad(&mut self, s: &str) -> Result<(), FmtError> {
        let n = s.chars().count();
        let take = if self.precision != 4294967295 && (self.precision as usize) < n { self.precision as usize } else { n };
        let width = if self.width == 4294967295 { 0 } else { self.width as usize };
        let pad = if width > take { width - take } else { 0 };
        let align = self.flags & 3;
        let left = if align == 3 { pad } else if align == 2 { pad / 2 } else { 0 };
        let mut k = 0;
        while k < left { self.buf.push(self.fill); k += 1; }
        let mut i = 0;
        for c in s.chars() { if i >= take { break; } self.buf.push(c); i += 1; }
        while k < pad { self.buf.push(self.fill); k += 1; }
        Ok(())
    }
}

// ---- Operator traits (`std::ops`). Their impls for primitive types are
// built into the trait solver (`infer/traits.rs`); structs and enums
// implement them to overload the operators.
#[lang = "Add"] pub trait Add<Rhs = Self> { type Output; fn add(self, rhs: Rhs) -> Self::Output; }
#[lang = "Sub"] pub trait Sub<Rhs = Self> { type Output; fn sub(self, rhs: Rhs) -> Self::Output; }
#[lang = "Mul"] pub trait Mul<Rhs = Self> { type Output; fn mul(self, rhs: Rhs) -> Self::Output; }
#[lang = "Div"] pub trait Div<Rhs = Self> { type Output; fn div(self, rhs: Rhs) -> Self::Output; }
#[lang = "Rem"] pub trait Rem<Rhs = Self> { type Output; fn rem(self, rhs: Rhs) -> Self::Output; }
#[lang = "BitAnd"] pub trait BitAnd<Rhs = Self> { type Output; fn bitand(self, rhs: Rhs) -> Self::Output; }
#[lang = "BitOr"] pub trait BitOr<Rhs = Self> { type Output; fn bitor(self, rhs: Rhs) -> Self::Output; }
#[lang = "BitXor"] pub trait BitXor<Rhs = Self> { type Output; fn bitxor(self, rhs: Rhs) -> Self::Output; }
#[lang = "Shl"] pub trait Shl<Rhs = Self> { type Output; fn shl(self, rhs: Rhs) -> Self::Output; }
#[lang = "Shr"] pub trait Shr<Rhs = Self> { type Output; fn shr(self, rhs: Rhs) -> Self::Output; }
#[lang = "Neg"] pub trait Neg { type Output; fn neg(self) -> Self::Output; }
#[lang = "Not"] pub trait Not { type Output; fn not(self) -> Self::Output; }
#[lang = "AddAssign"] pub trait AddAssign<Rhs = Self> { fn add_assign(&mut self, rhs: Rhs); }
#[lang = "SubAssign"] pub trait SubAssign<Rhs = Self> { fn sub_assign(&mut self, rhs: Rhs); }
#[lang = "MulAssign"] pub trait MulAssign<Rhs = Self> { fn mul_assign(&mut self, rhs: Rhs); }
#[lang = "DivAssign"] pub trait DivAssign<Rhs = Self> { fn div_assign(&mut self, rhs: Rhs); }
#[lang = "RemAssign"] pub trait RemAssign<Rhs = Self> { fn rem_assign(&mut self, rhs: Rhs); }
#[lang = "BitAndAssign"] pub trait BitAndAssign<Rhs = Self> { fn bitand_assign(&mut self, rhs: Rhs); }
#[lang = "BitOrAssign"] pub trait BitOrAssign<Rhs = Self> { fn bitor_assign(&mut self, rhs: Rhs); }
#[lang = "BitXorAssign"] pub trait BitXorAssign<Rhs = Self> { fn bitxor_assign(&mut self, rhs: Rhs); }
#[lang = "ShlAssign"] pub trait ShlAssign<Rhs = Self> { fn shl_assign(&mut self, rhs: Rhs); }
#[lang = "ShrAssign"] pub trait ShrAssign<Rhs = Self> { fn shr_assign(&mut self, rhs: Rhs); }
// ---- end of operator traits

// ---- Conversions (`std::convert`). `x.into()` goes through `From` of
// the target type.
#[lang = "From"] pub trait From<T> { fn from(value: T) -> Self; }
impl From<&str> for String { fn from(s: &str) -> String { String::from(s) } }
impl From<char> for String { fn from(c: char) -> String { c.to_string() } }
impl From<u8> for char { fn from(b: u8) -> char { b as char } }
// ---- end of conversions

// ---- Closure values (`let f = |x| ..;`, an argument of a generic
// function): the lifted function and a reference to the environment the
// closure captured.
#[lang = "Closure"] pub struct __Closure<F, E>(F, E);
// ---- end of closure values

impl Default for bool { fn default() -> bool { false } }
impl Default for char { fn default() -> char { '\0' } }
impl Default for String { fn default() -> String { String::new() } }
impl Default for &'static str { fn default() -> &'static str { "" } }
impl Debug for bool { fn fmt_debug(&self, out: &mut String) { let _ = write!(out, "{:?}", self); } }
impl Debug for char { fn fmt_debug(&self, out: &mut String) { let _ = write!(out, "{:?}", self); } }
impl Debug for str { fn fmt_debug(&self, out: &mut String) { let _ = write!(out, "{:?}", self); } }
impl Debug for String { fn fmt_debug(&self, out: &mut String) { self.as_str().fmt_debug(out) } }
impl PartialOrd for bool {
    fn partial_cmp(&self, other: &bool) -> Option<Ordering> { (*self as u8).partial_cmp(&(*other as u8)) }
}
impl Ord for bool { fn cmp(&self, other: &bool) -> Ordering { (*self as u8).cmp(&(*other as u8)) } }
impl PartialOrd for char {
    fn partial_cmp(&self, other: &char) -> Option<Ordering> { (*self as u32).partial_cmp(&(*other as u32)) }
}
impl Ord for char { fn cmp(&self, other: &char) -> Ordering { (*self as u32).cmp(&(*other as u32)) } }
impl PartialOrd for str {
    fn partial_cmp(&self, other: &str) -> Option<Ordering> { Some(self.cmp(other)) }
}
impl Ord for str {
    fn cmp(&self, other: &str) -> Ordering { self.__compare(other).cmp(&0) }
}
impl PartialOrd for String {
    fn partial_cmp(&self, other: &String) -> Option<Ordering> { Some(self.as_str().cmp(other.as_str())) }
}
impl Ord for String {
    fn cmp(&self, other: &String) -> Ordering { self.as_str().cmp(other.as_str()) }
}

impl char {
    pub const MAX: char = '\u{10FFFF}';
    #[intrinsic] pub fn is_alphabetic(self) -> bool { false }
    #[intrinsic] pub fn is_numeric(self) -> bool { false }
    #[intrinsic] pub fn is_alphanumeric(self) -> bool { false }
    #[intrinsic] pub fn is_whitespace(self) -> bool { false }
    #[intrinsic] pub fn is_uppercase(self) -> bool { false }
    #[intrinsic] pub fn is_lowercase(self) -> bool { false }
    #[intrinsic] pub fn to_string(&self) -> String { String::new() }
    #[intrinsic] pub fn from_u32(i: u32) -> Option<char> { None }
    #[intrinsic] pub fn from_digit(num: u32, radix: u32) -> Option<char> { None }
    pub const fn is_ascii(&self) -> bool { (*self as u32) < 128 }
    pub const fn is_ascii_digit(&self) -> bool { *self >= '0' && *self <= '9' }
    pub const fn is_ascii_hexdigit(&self) -> bool {
        self.is_ascii_digit() || (*self >= 'a' && *self <= 'f') || (*self >= 'A' && *self <= 'F')
    }
    pub const fn is_ascii_uppercase(&self) -> bool { *self >= 'A' && *self <= 'Z' }
    pub const fn is_ascii_lowercase(&self) -> bool { *self >= 'a' && *self <= 'z' }
    pub const fn is_ascii_alphabetic(&self) -> bool { self.is_ascii_uppercase() || self.is_ascii_lowercase() }
    pub const fn is_ascii_alphanumeric(&self) -> bool { self.is_ascii_alphabetic() || self.is_ascii_digit() }
    pub const fn is_ascii_whitespace(&self) -> bool {
        *self == ' ' || *self == '\t' || *self == '\n' || *self == '\r' || *self == '\x0C'
    }
    pub const fn is_ascii_punctuation(&self) -> bool {
        let c = *self as u32;
        (c >= 33 && c <= 47) || (c >= 58 && c <= 64) || (c >= 91 && c <= 96) || (c >= 123 && c <= 126)
    }
    pub const fn to_ascii_uppercase(&self) -> char {
        if self.is_ascii_lowercase() { ((*self as u8) - 32) as char } else { *self }
    }
    pub const fn to_ascii_lowercase(&self) -> char {
        if self.is_ascii_uppercase() { ((*self as u8) + 32) as char } else { *self }
    }
    pub const fn to_digit(self, radix: u32) -> Option<u32> {
        let c = self as u32;
        let d = if c >= 48 && c <= 57 { c - 48 }
            else if c >= 97 && c <= 122 { c - 97 + 10 }
            else if c >= 65 && c <= 90 { c - 65 + 10 }
            else { return None; };
        if d < radix { Some(d) } else { None }
    }
    pub const fn is_digit(self, radix: u32) -> bool { match self.to_digit(radix) { Some(_) => true, None => false } }
    pub const fn len_utf8(self) -> usize {
        let c = self as u32;
        if c < 0x80 { 1 } else if c < 0x800 { 2 } else if c < 0x10000 { 3 } else { 4 }
    }
}

impl bool {
    #[intrinsic] pub fn to_string(&self) -> String { String::new() }
}

impl str {
    #[intrinsic] pub fn len(&self) -> usize { 0 }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    #[intrinsic] pub fn starts_with(&self, pat: &str) -> bool { false }
    #[intrinsic] pub fn ends_with(&self, pat: &str) -> bool { false }
    #[intrinsic] pub fn contains(&self, pat: &str) -> bool { false }
    #[intrinsic] pub fn find(&self, pat: &str) -> Option<usize> { None }
    #[intrinsic] pub fn rfind(&self, pat: &str) -> Option<usize> { None }
    #[intrinsic] pub fn trim(&self) -> &str { self }
    #[intrinsic] pub fn trim_start(&self) -> &str { self }
    #[intrinsic] pub fn trim_end(&self) -> &str { self }
    #[intrinsic] pub fn to_uppercase(&self) -> String { String::new() }
    #[intrinsic] pub fn to_lowercase(&self) -> String { String::new() }
    #[intrinsic] pub fn to_ascii_uppercase(&self) -> String { String::new() }
    #[intrinsic] pub fn to_ascii_lowercase(&self) -> String { String::new() }
    #[intrinsic] pub fn to_string(&self) -> String { String::new() }
    #[intrinsic] pub fn to_owned(&self) -> String { String::new() }
    #[intrinsic] pub fn repeat(&self, n: usize) -> String { String::new() }
    #[intrinsic] pub fn replace(&self, from: &str, to: &str) -> String { String::new() }
    #[intrinsic] pub fn eq_ignore_ascii_case(&self, other: &str) -> bool { false }
    #[intrinsic] pub fn is_char_boundary(&self, index: usize) -> bool { false }
    #[intrinsic] pub fn strip_prefix(&self, prefix: &str) -> Option<&str> { None }
    #[intrinsic] pub fn strip_suffix(&self, suffix: &str) -> Option<&str> { None }
    #[intrinsic] pub fn split_at(&self, mid: usize) -> (&str, &str) { (self, self) }
    #[intrinsic] pub fn __compare(&self, other: &str) -> i32 { 0 }
    #[intrinsic] pub fn __slice(&self, start: usize, end: usize) -> &str { self }
    #[intrinsic] pub fn __next_char(&self, at: &mut usize) -> Option<char> { None }
    #[intrinsic] pub fn __prev_char(&self, at: &mut usize) -> Option<char> { None }
    #[intrinsic] pub fn __byte_at(&self, at: usize) -> u8 { 0 }
}

impl String {
    #[intrinsic] pub fn new() -> String { String::new() }
    #[intrinsic] pub fn with_capacity(capacity: usize) -> String { String::new() }
    #[intrinsic] pub fn from(s: &str) -> String { String::new() }
    #[intrinsic] pub fn as_str(&self) -> &str { "" }
    #[intrinsic] pub fn push(&mut self, c: char) {}
    #[intrinsic] pub fn push_str(&mut self, s: &str) {}
    #[intrinsic] pub fn pop(&mut self) -> Option<char> { None }
    #[intrinsic] pub fn clear(&mut self) {}
    #[intrinsic] pub fn truncate(&mut self, len: usize) {}
    #[intrinsic] pub fn insert(&mut self, idx: usize, c: char) {}
    #[intrinsic] pub fn insert_str(&mut self, idx: usize, s: &str) {}
    #[intrinsic] pub fn remove(&mut self, idx: usize) -> char { ' ' }
    #[intrinsic] pub fn clone(&self) -> String { String::new() }
    #[intrinsic] pub fn capacity(&self) -> usize { 0 }
}

pub fn __checked_i64_add(a: i64, b: i64) -> Option<i64> {
    let r = a.wrapping_add(b);
    if (a >= 0 && b >= 0 && r < 0) || (a < 0 && b < 0 && r >= 0) { None } else { Some(r) }
}
pub fn __checked_i64_sub(a: i64, b: i64) -> Option<i64> {
    let r = a.wrapping_sub(b);
    if (a >= 0 && b < 0 && r < 0) || (a < 0 && b >= 0 && r >= 0) { None } else { Some(r) }
}
pub fn __checked_i64_mul(a: i64, b: i64) -> Option<i64> {
    if a == 0 || b == 0 { return Some(0); }
    let r = a.wrapping_mul(b);
    if (a == -1 && b == i64::MIN) || (b == -1 && a == i64::MIN) || r / b != a { None } else { Some(r) }
}
pub fn __checked_u64_mul(a: u64, b: u64) -> Option<u64> {
    if a == 0 || b == 0 { return Some(0); }
    let r = a.wrapping_mul(b);
    if r / b != a { None } else { Some(r) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntErrorKind { Empty, InvalidDigit, PosOverflow, NegOverflow, Zero }
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParseIntError { kind: IntErrorKind }
impl ParseIntError {
    pub fn kind(&self) -> &IntErrorKind { &self.kind }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FloatErrorKind { Empty, Invalid }
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParseFloatError { kind: FloatErrorKind }

/// The error `str::parse` reports for an integer that did not parse.
pub fn __parse_int_error(s: &str, signed: bool) -> ParseIntError {
    let mut digits = 0;
    let mut neg = false;
    let mut first = true;
    let mut bad = false;
    for c in s.chars() {
        if first && (c == '+' || (c == '-' && signed)) {
            neg = c == '-';
        } else if c.is_ascii_digit() {
            digits += 1;
        } else {
            bad = true;
        }
        first = false;
    }
    let kind = if s.is_empty() {
        IntErrorKind::Empty
    } else if bad || digits == 0 {
        IntErrorKind::InvalidDigit
    } else if neg {
        IntErrorKind::NegOverflow
    } else {
        IntErrorKind::PosOverflow
    };
    ParseIntError { kind }
}
pub fn __parse_float_error(s: &str) -> ParseFloatError {
    ParseFloatError { kind: if s.is_empty() { FloatErrorKind::Empty } else { FloatErrorKind::Invalid } }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TryFromIntError(());

pub mod std {
    pub mod num {
        pub use super::super::TryFromIntError;
        pub use super::super::IntErrorKind;
        pub use super::super::ParseIntError;
        pub use super::super::ParseFloatError;
    }
    pub mod f32 {
        pub mod consts {
            pub const PI: f32 = 3.14159265358979323846264338327950288_f32;
            pub const TAU: f32 = 6.28318530717958647692528676655900577_f32;
            pub const E: f32 = 2.71828182845904523536028747135266250_f32;
            pub const FRAC_PI_2: f32 = 1.57079632679489661923132169163975144_f32;
            pub const FRAC_PI_3: f32 = 1.04719755119659774615421446109316763_f32;
            pub const FRAC_PI_4: f32 = 0.785398163397448309615660845819875721_f32;
            pub const FRAC_PI_6: f32 = 0.52359877559829887307710723054658381_f32;
            pub const FRAC_PI_8: f32 = 0.39269908169872415480783042290993786_f32;
            pub const FRAC_1_PI: f32 = 0.318309886183790671537767526745028724_f32;
            pub const SQRT_2: f32 = 1.41421356237309504880168872420969808_f32;
            pub const FRAC_1_SQRT_2: f32 = 0.707106781186547524400844362104849039_f32;
            pub const LN_2: f32 = 0.693147180559945309417232121458176568_f32;
            pub const LN_10: f32 = 2.30258509299404568401799145468436421_f32;
        }
    }
    pub mod f64 {
        pub mod consts {
            pub const PI: f64 = 3.14159265358979323846264338327950288_f64;
            pub const TAU: f64 = 6.28318530717958647692528676655900577_f64;
            pub const E: f64 = 2.71828182845904523536028747135266250_f64;
            pub const FRAC_PI_2: f64 = 1.57079632679489661923132169163975144_f64;
            pub const FRAC_PI_3: f64 = 1.04719755119659774615421446109316763_f64;
            pub const FRAC_PI_4: f64 = 0.785398163397448309615660845819875721_f64;
            pub const FRAC_PI_6: f64 = 0.52359877559829887307710723054658381_f64;
            pub const FRAC_PI_8: f64 = 0.39269908169872415480783042290993786_f64;
            pub const FRAC_1_PI: f64 = 0.318309886183790671537767526745028724_f64;
            pub const SQRT_2: f64 = 1.41421356237309504880168872420969808_f64;
            pub const FRAC_1_SQRT_2: f64 = 0.707106781186547524400844362104849039_f64;
            pub const LN_2: f64 = 0.693147180559945309417232121458176568_f64;
            pub const LN_10: f64 = 2.30258509299404568401799145468436421_f64;
        }
    }
    pub mod cmp {
        pub fn min<T: Ord>(a: T, b: T) -> T { if a > b { b } else { a } }
        pub fn max<T: Ord>(a: T, b: T) -> T { if a > b { a } else { b } }
        pub use super::super::Ordering;
        pub use super::super::PartialEq;
        pub use super::super::PartialOrd;
        pub use super::super::Ord;
        pub use super::super::Eq;
    }
    pub mod mem {
        pub fn swap<T>(a: &mut T, b: &mut T) { let t = *a; *a = *b; *b = t; }
        pub fn replace<T>(dest: &mut T, src: T) -> T { let old = *dest; *dest = src; old }
        pub fn take<T: Default>(dest: &mut T) -> T { let old = *dest; *dest = T::default(); old }
    }
    pub mod clone { pub use super::super::Clone; }
    pub mod ops {
        pub use super::super::{Add, Sub, Mul, Div, Rem, Neg, Not, BitAnd, BitOr, BitXor, Shl, Shr};
        pub use super::super::{AddAssign, SubAssign, MulAssign, DivAssign, RemAssign};
        pub use super::super::{BitAndAssign, BitOrAssign, BitXorAssign, ShlAssign, ShrAssign};
        pub use Range;
        pub use RangeInclusive;
    }
    pub mod default { pub use super::super::Default; }
    pub mod convert { pub use super::super::From; }
    pub mod fmt {
        pub use super::super::Debug;
        pub use super::super::Display;
        pub use super::super::Formatter;
        pub use super::super::FmtError as Error;
        pub type Result = super::super::__FmtResult;
    }
    pub mod marker { pub use super::super::Copy; }
    pub mod borrow { pub use Cow; }
    pub mod string { pub use String; }
    pub mod option { pub use Option; }
    pub mod result { pub use Result; }
    pub mod vec { pub use Vec; }
}
"#;

/// Full prelude source.
pub fn source() -> String {
    let mut out = String::from(TRAITS);
    for &(ty, bits, min, max) in SIGNED {
        int_impl(&mut out, ty, bits, min, max, true);
    }
    for &(ty, bits, max) in UNSIGNED {
        int_impl(&mut out, ty, bits, "0", max, false);
    }
    for ty in ["f32", "f64"] {
        float_impl(&mut out, ty);
    }
    let ints = SIGNED
        .iter()
        .map(|t| (t.0, true))
        .chain(UNSIGNED.iter().map(|t| (t.0, false)));
    let mut uses = String::new();
    for (ty, signed) in ints {
        let name = non_zero(&mut out, ty, signed);
        let _ = writeln!(uses, "        pub use super::super::{name};");
    }
    out.replace(
        "    pub mod num {\n",
        &format!("    pub mod num {{\n{uses}"),
    )
}

/// `core::num::NonZero*` for one integer type; returns its name.
fn non_zero(out: &mut String, ty: &str, signed: bool) -> String {
    let name = format!("NonZero{}{}", ty[..1].to_uppercase(), &ty[1..]);
    let min = if signed {
        format!("{ty}::MIN")
    } else {
        "1".to_string()
    };
    let _ = write!(
        out,
        r#"
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct {name}({ty});
impl {name} {{
    pub const MIN: {name} = {name}({min});
    pub const MAX: {name} = {name}({ty}::MAX);
    pub const BITS: u32 = {ty}::BITS;
    pub const fn new(n: {ty}) -> Option<{name}> {{ if n == 0 {{ None }} else {{ Some({name}(n)) }} }}
    pub const fn get(self) -> {ty} {{ self.0 }}
}}
impl Debug for {name} {{ fn fmt_debug(&self, out: &mut String) {{ let _ = write!(out, "{{:?}}", self.0); }} }}
impl PartialOrd for {name} {{
    fn partial_cmp(&self, other: &{name}) -> Option<Ordering> {{ Some(self.cmp(other)) }}
}}
impl Ord for {name} {{
    fn cmp(&self, other: &{name}) -> Ordering {{ self.0.cmp(&other.0) }}
}}
"#
    );
    name
}

fn int_impl(out: &mut String, ty: &str, bits: u32, min: &str, max: &str, signed: bool) {
    let wide = if bits <= 32 { "i64" } else { "" };
    let _ = write!(
        out,
        r#"
impl {ty} {{
    pub const MIN: {ty} = {min_lit};
    pub const MAX: {ty} = {max};
    pub const BITS: u32 = {bits};
    pub const fn wrapping_add(self, rhs: {ty}) -> {ty} {{ self + rhs }}
    pub const fn wrapping_sub(self, rhs: {ty}) -> {ty} {{ self - rhs }}
    pub const fn wrapping_mul(self, rhs: {ty}) -> {ty} {{ self * rhs }}
    pub const fn wrapping_div(self, rhs: {ty}) -> {ty} {{ self / rhs }}
    pub const fn wrapping_rem(self, rhs: {ty}) -> {ty} {{ self % rhs }}
    pub const fn wrapping_neg(self) -> {ty} {{ (0 as {ty}) - self }}
    pub const fn wrapping_shl(self, rhs: u32) -> {ty} {{ self << (rhs % {bits}) }}
    pub const fn wrapping_shr(self, rhs: u32) -> {ty} {{ self >> (rhs % {bits}) }}
    pub const fn wrapping_pow(self, exp: u32) -> {ty} {{ self.pow(exp) }}
    pub const fn pow(self, exp: u32) -> {ty} {{
        let mut base = self;
        let mut e = exp;
        let mut acc: {ty} = 1;
        while e > 0 {{
            if e & 1 == 1 {{ acc = acc * base; }}
            e = e >> 1;
            if e > 0 {{ base = base * base; }}
        }}
        acc
    }}
    pub const fn checked_div(self, rhs: {ty}) -> Option<{ty}> {{
        if rhs == 0 {{ None }} else if {signed} && self == {ty}::MIN && rhs == (0 as {ty}).wrapping_sub(1) {{ None }} else {{ Some(self / rhs) }}
    }}
    pub const fn checked_rem(self, rhs: {ty}) -> Option<{ty}> {{
        if rhs == 0 {{ None }} else if {signed} && self == {ty}::MIN && rhs == (0 as {ty}).wrapping_sub(1) {{ None }} else {{ Some(self % rhs) }}
    }}
    pub const fn checked_pow(self, exp: u32) -> Option<{ty}> {{
        let mut acc: {ty} = 1;
        let mut i = 0;
        while i < exp {{
            match acc.checked_mul(self) {{ Some(v) => acc = v, None => return None }}
            i += 1;
        }}
        Some(acc)
    }}
    pub const fn saturating_add(self, rhs: {ty}) -> {ty} {{
        match self.checked_add(rhs) {{ Some(v) => v, None => if {signed} && rhs < (1 as {ty}) - 1 {{ {ty}::MIN }} else {{ {ty}::MAX }} }}
    }}
    pub const fn saturating_sub(self, rhs: {ty}) -> {ty} {{
        match self.checked_sub(rhs) {{ Some(v) => v, None => if {signed} && rhs < (1 as {ty}) - 1 {{ {ty}::MAX }} else {{ {ty}::MIN }} }}
    }}
    pub const fn saturating_mul(self, rhs: {ty}) -> {ty} {{
        match self.checked_mul(rhs) {{
            Some(v) => v,
            None => if {signed} && ((self < (1 as {ty}) - 1) != (rhs < (1 as {ty}) - 1)) {{ {ty}::MIN }} else {{ {ty}::MAX }},
        }}
    }}
    pub const fn saturating_pow(self, exp: u32) -> {ty} {{
        match self.checked_pow(exp) {{
            Some(v) => v,
            None => if {signed} && self < (1 as {ty}) - 1 && exp % 2 == 1 {{ {ty}::MIN }} else {{ {ty}::MAX }},
        }}
    }}
    pub const fn count_ones(self) -> u32 {{
        let mut n = 0u32;
        let mut i = 0u32;
        while i < {bits} {{ if (self >> i) & 1 == 1 {{ n += 1; }} i += 1; }}
        n
    }}
    pub const fn count_zeros(self) -> u32 {{ {bits} - self.count_ones() }}
    pub const fn leading_zeros(self) -> u32 {{
        let mut i = 0u32;
        while i < {bits} {{ if (self >> ({bits} - 1 - i)) & 1 == 1 {{ return i; }} i += 1; }}
        {bits}
    }}
    pub const fn trailing_zeros(self) -> u32 {{
        let mut i = 0u32;
        while i < {bits} {{ if (self >> i) & 1 == 1 {{ return i; }} i += 1; }}
        {bits}
    }}
    pub const fn is_power_of_two(self) -> bool {{ self > 0 && (self & (self - 1)) == 0 }}
    pub const fn checked_ilog2(self) -> Option<u32> {{
        if self < 1 {{ None }} else {{ Some({bits} - 1 - self.leading_zeros()) }}
    }}
    pub const fn ilog2(self) -> u32 {{
        match self.checked_ilog2() {{
            Some(v) => v,
            None => panic!("argument of integer logarithm must be positive"),
        }}
    }}
    pub const fn checked_ilog10(self) -> Option<u32> {{
        if self < 1 {{
            None
        }} else {{
            let mut n = 0u32;
            let mut v = self;
            while v >= 10 {{
                v = v / 10;
                n += 1;
            }}
            Some(n)
        }}
    }}
    pub const fn ilog10(self) -> u32 {{
        match self.checked_ilog10() {{
            Some(v) => v,
            None => panic!("argument of integer logarithm must be positive"),
        }}
    }}
    pub const fn checked_ilog(self, base: {ty}) -> Option<u32> {{
        if self < 1 || base < 2 {{
            None
        }} else {{
            let mut n = 0u32;
            let mut v = self;
            while v >= base {{
                v = v / base;
                n += 1;
            }}
            Some(n)
        }}
    }}
    pub const fn ilog(self, base: {ty}) -> u32 {{
        match self.checked_ilog(base) {{
            Some(v) => v,
            None => panic!("argument of integer logarithm must be positive"),
        }}
    }}
    pub const fn abs_diff(self, other: {ty}) -> {uty} {{
        if self < other {{ (other as {uty}).wrapping_sub(self as {uty}) }} else {{ (self as {uty}).wrapping_sub(other as {uty}) }}
    }}
    #[intrinsic] pub fn to_string(&self) -> String {{ String::new() }}
}}
impl Default for {ty} {{ fn default() -> {ty} {{ 0 }} }}
impl Debug for {ty} {{ fn fmt_debug(&self, out: &mut String) {{ let _ = write!(out, "{{:?}}", self); }} }}
impl PartialOrd for {ty} {{
    fn partial_cmp(&self, other: &{ty}) -> Option<Ordering> {{ Some(self.cmp(other)) }}
}}
impl Ord for {ty} {{
    fn cmp(&self, other: &{ty}) -> Ordering {{
        if *self < *other {{ Ordering::Less }} else if *self > *other {{ Ordering::Greater }} else {{ Ordering::Equal }}
    }}
}}
"#,
        min_lit = if signed {
            format!("{min}_{ty}")
        } else {
            min.to_string()
        },
        uty = if signed {
            ty.replace('i', "u")
        } else {
            ty.to_string()
        },
    );
    // Unsigned signed-delta arithmetic (`saturating_add_signed`, `checked_add_signed`, `wrapping_add_signed`).
    if !signed {
        let sty = ty.replacen('u', "i", 1);
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn checked_add_signed(self, rhs: {sty}) -> Option<{ty}> {{
        if rhs >= 0 {{
            self.checked_add(rhs as {ty})
        }} else {{
            let mag = if rhs == {sty}::MIN {{ (1 as {ty}) << ({bits} - 1) }} else {{ (-rhs) as {ty} }};
            self.checked_sub(mag)
        }}
    }}
    pub const fn saturating_add_signed(self, rhs: {sty}) -> {ty} {{
        if rhs >= 0 {{
            self.saturating_add(rhs as {ty})
        }} else {{
            let mag = if rhs == {sty}::MIN {{ (1 as {ty}) << ({bits} - 1) }} else {{ (-rhs) as {ty} }};
            self.saturating_sub(mag)
        }}
    }}
    pub const fn wrapping_add_signed(self, rhs: {sty}) -> {ty} {{
        self.wrapping_add(rhs as {ty})
    }}
}}
"#
        );
    }
    // Byte order conversions; `isize` / `usize` are 64 bits natively.
    if !ty.ends_with("size") {
        let n = bits / 8;
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn to_le_bytes(self) -> [u8; {n}] {{
        let mut out = [0u8; {n}];
        let mut i = 0;
        while i < {n} {{ out[i] = (self >> ((i as u32) * 8)) as u8; i += 1; }}
        out
    }}
    pub const fn to_be_bytes(self) -> [u8; {n}] {{
        let mut out = [0u8; {n}];
        let mut i = 0;
        while i < {n} {{ out[{n} - 1 - i] = (self >> ((i as u32) * 8)) as u8; i += 1; }}
        out
    }}
    pub const fn to_ne_bytes(self) -> [u8; {n}] {{ self.to_le_bytes() }}
    pub const fn from_le_bytes(bytes: [u8; {n}]) -> {ty} {{
        let mut r: {ty} = 0;
        let mut i = 0;
        while i < {n} {{ r = r | ((bytes[i] as {ty}) << ((i as u32) * 8)); i += 1; }}
        r
    }}
    pub const fn from_be_bytes(bytes: [u8; {n}]) -> {ty} {{
        let mut r: {ty} = 0;
        let mut i = 0;
        while i < {n} {{ r = r | ((bytes[{n} - 1 - i] as {ty}) << ((i as u32) * 8)); i += 1; }}
        r
    }}
    pub const fn from_ne_bytes(bytes: [u8; {n}]) -> {ty} {{ {ty}::from_le_bytes(bytes) }}
}}
"#
        );
    }
    // Overflow checks.
    if !wide.is_empty() {
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn checked_add(self, rhs: {ty}) -> Option<{ty}> {{
        let r = (self as i64) + (rhs as i64);
        if r < ({ty}::MIN as i64) || r > ({ty}::MAX as i64) {{ None }} else {{ Some(r as {ty}) }}
    }}
    pub const fn checked_sub(self, rhs: {ty}) -> Option<{ty}> {{
        let r = (self as i64) - (rhs as i64);
        if r < ({ty}::MIN as i64) || r > ({ty}::MAX as i64) {{ None }} else {{ Some(r as {ty}) }}
    }}
    pub const fn checked_mul(self, rhs: {ty}) -> Option<{ty}> {{
        let r = (self as i64).wrapping_mul(rhs as i64);
        if {big_mul} || r < ({ty}::MIN as i64) || r > ({ty}::MAX as i64) {{ None }} else {{ Some(r as {ty}) }}
    }}
}}
"#,
            // A 32-bit unsigned product can exceed i64; detect with a division check.
            big_mul = if bits == 32 && !signed {
                "(self != 0 && (self as u64).wrapping_mul(rhs as u64) / (self as u64) != rhs as u64)"
            } else {
                "false"
            },
        );
    } else if signed {
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn checked_add(self, rhs: {ty}) -> Option<{ty}> {{ __checked_i64_add(self, rhs) }}
    pub const fn checked_sub(self, rhs: {ty}) -> Option<{ty}> {{ __checked_i64_sub(self, rhs) }}
    pub const fn checked_mul(self, rhs: {ty}) -> Option<{ty}> {{ __checked_i64_mul(self, rhs) }}
}}
"#
        );
    } else {
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn checked_add(self, rhs: {ty}) -> Option<{ty}> {{ let r = self.wrapping_add(rhs); if r < self {{ None }} else {{ Some(r) }} }}
    pub const fn checked_sub(self, rhs: {ty}) -> Option<{ty}> {{ if rhs > self {{ None }} else {{ Some(self - rhs) }} }}
    pub const fn checked_mul(self, rhs: {ty}) -> Option<{ty}> {{ __checked_u64_mul(self, rhs) }}
}}
"#
        );
    }
    if signed {
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn abs(self) -> {ty} {{ if self < 0 {{ self.wrapping_neg() }} else {{ self }} }}
    pub const fn unsigned_abs(self) -> {uty} {{ self.abs() as {uty} }}
    pub const fn signum(self) -> {ty} {{ if self < 0 {{ -1 }} else if self > 0 {{ 1 }} else {{ 0 }} }}
    pub const fn is_positive(self) -> bool {{ self > 0 }}
    pub const fn is_negative(self) -> bool {{ self < 0 }}
    pub const fn checked_neg(self) -> Option<{ty}> {{ if self == {ty}::MIN {{ None }} else {{ Some(-self) }} }}
    pub const fn checked_abs(self) -> Option<{ty}> {{ if self == {ty}::MIN {{ None }} else {{ Some(self.abs()) }} }}
    pub const fn saturating_neg(self) -> {ty} {{ if self == {ty}::MIN {{ {ty}::MAX }} else {{ -self }} }}
    pub const fn saturating_abs(self) -> {ty} {{ if self == {ty}::MIN {{ {ty}::MAX }} else {{ self.abs() }} }}
    pub const fn wrapping_abs(self) -> {ty} {{ self.abs() }}
    pub const fn rem_euclid(self, rhs: {ty}) -> {ty} {{
        let r = self % rhs;
        if r < 0 {{ if rhs < 0 {{ r.wrapping_sub(rhs) }} else {{ r.wrapping_add(rhs) }} }} else {{ r }}
    }}
    pub const fn div_euclid(self, rhs: {ty}) -> {ty} {{
        let q = self / rhs;
        if self % rhs < 0 {{ if rhs > 0 {{ q - 1 }} else {{ q + 1 }} }} else {{ q }}
    }}
}}
"#,
            uty = ty.replace('i', "u"),
        );
    } else {
        let _ = write!(
            out,
            r#"
impl {ty} {{
    pub const fn rem_euclid(self, rhs: {ty}) -> {ty} {{ self % rhs }}
    pub const fn div_euclid(self, rhs: {ty}) -> {ty} {{ self / rhs }}
    pub const fn div_ceil(self, rhs: {ty}) -> {ty} {{
        let d = self / rhs;
        if self % rhs > 0 {{ d + 1 }} else {{ d }}
    }}
    pub const fn is_multiple_of(self, rhs: {ty}) -> bool {{ if rhs == 0 {{ self == 0 }} else {{ self % rhs == 0 }} }}
    pub const fn next_power_of_two(self) -> {ty} {{
        let mut p: {ty} = 1;
        while p < self {{ p = p << 1; }}
        p
    }}
}}
"#
        );
    }
}

fn float_impl(out: &mut String, ty: &str) {
    let _ = write!(
        out,
        r#"
impl {ty} {{
    pub const MAX: {ty} = {ty}::__max();
    pub const MIN: {ty} = -{ty}::__max();
    pub const EPSILON: {ty} = {ty}::__epsilon();
    pub const MIN_POSITIVE: {ty} = {ty}::__min_positive();
    pub const INFINITY: {ty} = 1.0 / 0.0;
    pub const NEG_INFINITY: {ty} = -1.0 / 0.0;
    pub const NAN: {ty} = 0.0 / 0.0;
    #[intrinsic] pub const fn __max() -> {ty} {{ 0.0 }}
    #[intrinsic] pub const fn __epsilon() -> {ty} {{ 0.0 }}
    #[intrinsic] pub const fn __min_positive() -> {ty} {{ 0.0 }}
    #[intrinsic] pub fn abs(self) -> {ty} {{ self }}
    #[intrinsic] pub fn sqrt(self) -> {ty} {{ self }}
    #[intrinsic] pub fn cbrt(self) -> {ty} {{ self }}
    #[intrinsic] pub fn sin(self) -> {ty} {{ self }}
    #[intrinsic] pub fn cos(self) -> {ty} {{ self }}
    #[intrinsic] pub fn tan(self) -> {ty} {{ self }}
    #[intrinsic] pub fn asin(self) -> {ty} {{ self }}
    #[intrinsic] pub fn acos(self) -> {ty} {{ self }}
    #[intrinsic] pub fn atan(self) -> {ty} {{ self }}
    #[intrinsic] pub fn atan2(self, other: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn sinh(self) -> {ty} {{ self }}
    #[intrinsic] pub fn cosh(self) -> {ty} {{ self }}
    #[intrinsic] pub fn tanh(self) -> {ty} {{ self }}
    #[intrinsic] pub fn exp(self) -> {ty} {{ self }}
    #[intrinsic] pub fn exp2(self) -> {ty} {{ self }}
    #[intrinsic] pub fn ln(self) -> {ty} {{ self }}
    #[intrinsic] pub fn log(self, base: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn log2(self) -> {ty} {{ self }}
    #[intrinsic] pub fn log10(self) -> {ty} {{ self }}
    #[intrinsic] pub fn powi(self, n: i32) -> {ty} {{ self }}
    #[intrinsic] pub fn powf(self, n: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn floor(self) -> {ty} {{ self }}
    #[intrinsic] pub fn ceil(self) -> {ty} {{ self }}
    #[intrinsic] pub fn round(self) -> {ty} {{ self }}
    #[intrinsic] pub fn trunc(self) -> {ty} {{ self }}
    #[intrinsic] pub fn hypot(self, other: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn mul_add(self, a: {ty}, b: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn min(self, other: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn max(self, other: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn rem_euclid(self, rhs: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn div_euclid(self, rhs: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn copysign(self, sign: {ty}) -> {ty} {{ self }}
    #[intrinsic] pub fn to_string(&self) -> String {{ String::new() }}
    #[intrinsic] pub fn to_bits(self) -> {bits_ty} {{ 0 }}
    #[intrinsic] pub fn from_bits(v: {bits_ty}) -> {ty} {{ 0.0 }}
    pub fn fract(self) -> {ty} {{ self - self.trunc() }}
    pub fn signum(self) -> {ty} {{ if self.is_nan() {{ self }} else if self.is_sign_negative() {{ -1.0 }} else {{ 1.0 }} }}
    pub fn is_nan(self) -> bool {{ self != self }}
    pub fn is_infinite(self) -> bool {{ self == {ty}::INFINITY || self == {ty}::NEG_INFINITY }}
    pub fn is_finite(self) -> bool {{ !self.is_nan() && !self.is_infinite() }}
    pub fn is_sign_negative(self) -> bool {{ (self.to_bits() >> {sign_shift}) == 1 }}
    pub fn is_sign_positive(self) -> bool {{ !self.is_sign_negative() }}
    pub fn clamp(self, min: {ty}, max: {ty}) -> {ty} {{
        assert!(min <= max);
        let mut x = self;
        if x < min {{ x = min; }}
        if x > max {{ x = max; }}
        x
    }}
    pub fn to_radians(self) -> {ty} {{ self * (std::{ty}::consts::PI / 180.0) }}
    pub fn to_degrees(self) -> {ty} {{ self * (180.0 / std::{ty}::consts::PI) }}
    pub fn recip(self) -> {ty} {{ 1.0 / self }}
    pub fn lerp_to(self, other: {ty}, t: {ty}) -> {ty} {{ self + (other - self) * t }}
    pub fn total_cmp(&self, other: &{ty}) -> Ordering {{
        let mut l = self.to_bits() as {sbits_ty};
        let mut r = other.to_bits() as {sbits_ty};
        l = l ^ ((((l >> {sign_shift}) as {bits_ty}) >> 1) as {sbits_ty});
        r = r ^ ((((r >> {sign_shift}) as {bits_ty}) >> 1) as {sbits_ty});
        l.cmp(&r)
    }}
}}
impl Default for {ty} {{ fn default() -> {ty} {{ 0.0 }} }}
impl Debug for {ty} {{ fn fmt_debug(&self, out: &mut String) {{ let _ = write!(out, "{{:?}}", self); }} }}
impl PartialOrd for {ty} {{
    fn partial_cmp(&self, other: &{ty}) -> Option<Ordering> {{
        if *self < *other {{ Some(Ordering::Less) }}
        else if *self > *other {{ Some(Ordering::Greater) }}
        else if *self == *other {{ Some(Ordering::Equal) }}
        else {{ None }}
    }}
}}
"#,
        bits_ty = if ty == "f32" { "u32" } else { "u64" },
        sbits_ty = if ty == "f32" { "i32" } else { "i64" },
        sign_shift = if ty == "f32" { 31 } else { 63 },
    );
}
