//! Typed numeric values and operations for the slot-based value model.
//!
//! Every arithmetic, comparison, bitwise, shift and `as` conversion instruction
//! names a [`NumKind`]. Results match native release builds: integers wrap,
//! narrow integers are truncated and sign- or zero-extended after every
//! operation, float-to-integer `as` saturates and maps NaN to zero, and
//! `Fixed` uses the arithmetic of [`mirui::types::Fixed`] itself. Cases where a
//! native build panics in release too (division by zero, `MIN / -1`) report a
//! [`NumFault`] that the interpreter turns into a trap.

use mirui::types::Fixed;

use crate::val::{Val, ValTag};

/// Numeric kind operand of typed instructions (low nibble of `aux`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumKind {
    I8 = 0,
    I16 = 1,
    I32 = 2,
    I64 = 3,
    U8 = 4,
    U16 = 5,
    U32 = 6,
    U64 = 7,
    F32 = 8,
    F64 = 9,
    Fixed = 10,
}

impl NumKind {
    pub const ALL: [Self; 11] = [
        Self::I8,
        Self::I16,
        Self::I32,
        Self::I64,
        Self::U8,
        Self::U16,
        Self::U32,
        Self::U64,
        Self::F32,
        Self::F64,
        Self::Fixed,
    ];

    pub const fn from_u8(raw: u8) -> Option<Self> {
        if (raw as usize) < Self::ALL.len() {
            Some(Self::ALL[raw as usize])
        } else {
            None
        }
    }

    /// Number of value slots one value of this kind occupies.
    pub const fn slots(self) -> u16 {
        match self {
            Self::I64 | Self::U64 | Self::F64 => 2,
            _ => 1,
        }
    }

    pub const fn is_int(self) -> bool {
        matches!(
            self,
            Self::I8
                | Self::I16
                | Self::I32
                | Self::I64
                | Self::U8
                | Self::U16
                | Self::U32
                | Self::U64
        )
    }

    pub const fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    pub const fn is_signed(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::F32 | Self::F64 | Self::Fixed
        )
    }
}

/// Binary arithmetic / bitwise operator (high nibble of `aux` for `Op::Arith`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add = 0,
    Sub = 1,
    Mul = 2,
    Div = 3,
    Rem = 4,
    And = 5,
    Or = 6,
    Xor = 7,
    Shl = 8,
    Shr = 9,
}

impl ArithOp {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        Some(match raw {
            0 => Self::Add,
            1 => Self::Sub,
            2 => Self::Mul,
            3 => Self::Div,
            4 => Self::Rem,
            5 => Self::And,
            6 => Self::Or,
            7 => Self::Xor,
            8 => Self::Shl,
            9 => Self::Shr,
            _ => return None,
        })
    }

    /// Whether `kind` supports this operator (mirrors which Rust impls exist).
    pub const fn accepts(self, kind: NumKind) -> bool {
        match self {
            Self::Add | Self::Sub | Self::Mul | Self::Div => true,
            Self::Rem => !matches!(kind, NumKind::Fixed),
            Self::And | Self::Or | Self::Xor | Self::Shl | Self::Shr => kind.is_int(),
        }
    }

    /// Shifts take a one-slot `u32` amount regardless of the shifted kind.
    pub const fn rhs_slots(self, kind: NumKind) -> u16 {
        match self {
            Self::Shl | Self::Shr => 1,
            _ => kind.slots(),
        }
    }
}

/// Comparison operator (high nibble of `aux` for `Op::Cmp`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq = 0,
    Ne = 1,
    Lt = 2,
    Le = 3,
    Gt = 4,
    Ge = 5,
}

impl CmpOp {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        Some(match raw {
            0 => Self::Eq,
            1 => Self::Ne,
            2 => Self::Lt,
            3 => Self::Le,
            4 => Self::Gt,
            5 => Self::Ge,
            _ => return None,
        })
    }
}

/// Unary operator (high nibble of `aux` for `Op::Unary`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg = 0,
    Not = 1,
}

impl UnaryOp {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        Some(match raw {
            0 => Self::Neg,
            1 => Self::Not,
            _ => return None,
        })
    }

    pub const fn accepts(self, kind: NumKind) -> bool {
        match self {
            Self::Neg => kind.is_signed(),
            Self::Not => kind.is_int(),
        }
    }
}

/// Why a numeric operation could not produce a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumFault {
    /// Integer division or remainder by zero, or `Fixed` division by zero.
    DivideByZero,
    /// `MIN / -1` or `MIN % -1` on a signed integer.
    Overflow,
    /// An operand slot does not hold a numeric value, or the operator does not
    /// apply to the kind.
    Type,
}

/// A decoded native numeric value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
    Fixed(Fixed),
}

/// Raw 32-bit data of a numeric slot.
fn word(val: Val) -> Result<u32, NumFault> {
    match val.tag_enum() {
        Some(
            ValTag::Bool | ValTag::I32 | ValTag::U32 | ValTag::F32 | ValTag::Fixed | ValTag::Word,
        ) => Ok(val.data),
        _ => Err(NumFault::Type),
    }
}

fn pair(slots: &[Val]) -> Result<u64, NumFault> {
    match slots {
        [lo, hi, ..] => Ok(u64::from(word(*lo)?) | (u64::from(word(*hi)?) << 32)),
        _ => Err(NumFault::Type),
    }
}

impl Num {
    pub const fn kind(self) -> NumKind {
        match self {
            Self::I8(_) => NumKind::I8,
            Self::I16(_) => NumKind::I16,
            Self::I32(_) => NumKind::I32,
            Self::I64(_) => NumKind::I64,
            Self::U8(_) => NumKind::U8,
            Self::U16(_) => NumKind::U16,
            Self::U32(_) => NumKind::U32,
            Self::U64(_) => NumKind::U64,
            Self::F32(_) => NumKind::F32,
            Self::F64(_) => NumKind::F64,
            Self::Fixed(_) => NumKind::Fixed,
        }
    }

    /// Decode `kind.slots()` slots. Narrow integers are re-truncated, so a
    /// slot holding an out-of-range word still yields the native value.
    pub fn read(kind: NumKind, slots: &[Val]) -> Result<Self, NumFault> {
        let first = *slots.first().ok_or(NumFault::Type)?;
        Ok(match kind {
            NumKind::I8 => Self::I8(word(first)? as i8),
            NumKind::I16 => Self::I16(word(first)? as i16),
            NumKind::I32 => Self::I32(word(first)? as i32),
            NumKind::U8 => Self::U8(word(first)? as u8),
            NumKind::U16 => Self::U16(word(first)? as u16),
            NumKind::U32 => Self::U32(word(first)?),
            NumKind::F32 => Self::F32(f32::from_bits(word(first)?)),
            NumKind::Fixed => Self::Fixed(Fixed::from_bits(word(first)? as i32)),
            NumKind::I64 => Self::I64(pair(slots)? as i64),
            NumKind::U64 => Self::U64(pair(slots)?),
            NumKind::F64 => Self::F64(f64::from_bits(pair(slots)?)),
        })
    }

    /// Encode into `out[..kind.slots()]`; returns the slot count written.
    pub fn write(self, out: &mut [Val]) -> usize {
        let wide = |out: &mut [Val], bits: u64| {
            out[0] = Val::word(bits as u32);
            out[1] = Val::word((bits >> 32) as u32);
            2
        };
        match self {
            Self::I8(v) => single(out, Val::i32(i32::from(v))),
            Self::I16(v) => single(out, Val::i32(i32::from(v))),
            Self::I32(v) => single(out, Val::i32(v)),
            Self::U8(v) => single(out, Val::u32(u32::from(v))),
            Self::U16(v) => single(out, Val::u32(u32::from(v))),
            Self::U32(v) => single(out, Val::u32(v)),
            Self::F32(v) => single(out, Val::f32(v)),
            Self::Fixed(v) => single(out, Val::fixed(v)),
            Self::I64(v) => wide(out, v as u64),
            Self::U64(v) => wide(out, v),
            Self::F64(v) => wide(out, v.to_bits()),
        }
    }

    /// `as` conversion with native semantics. Conversions involving `Fixed`
    /// go through `Fixed::from_int(x as i32)` / `Fixed::to_int()` for integers
    /// and `Fixed::from_f32(x as f32)` / `Fixed::to_f32()` for floats.
    pub fn cast(self, to: NumKind) -> Self {
        macro_rules! to {
            ($v:expr) => {
                match to {
                    NumKind::I8 => Num::I8($v as i8),
                    NumKind::I16 => Num::I16($v as i16),
                    NumKind::I32 => Num::I32($v as i32),
                    NumKind::I64 => Num::I64($v as i64),
                    NumKind::U8 => Num::U8($v as u8),
                    NumKind::U16 => Num::U16($v as u16),
                    NumKind::U32 => Num::U32($v as u32),
                    NumKind::U64 => Num::U64($v as u64),
                    NumKind::F32 => Num::F32($v as f32),
                    NumKind::F64 => Num::F64($v as f64),
                    NumKind::Fixed => unreachable!(),
                }
            };
        }
        if to == NumKind::Fixed {
            return Self::Fixed(match self {
                Self::Fixed(v) => v,
                Self::F32(v) => Fixed::from_f32(v),
                Self::F64(v) => Fixed::from_f32(v as f32),
                other => match other.cast(NumKind::I32) {
                    Self::I32(v) => Fixed::from_int(v),
                    _ => unreachable!(),
                },
            });
        }
        match self {
            Self::I8(v) => to!(v),
            Self::I16(v) => to!(v),
            Self::I32(v) => to!(v),
            Self::I64(v) => to!(v),
            Self::U8(v) => to!(v),
            Self::U16(v) => to!(v),
            Self::U32(v) => to!(v),
            Self::U64(v) => to!(v),
            Self::F32(v) => to!(v),
            Self::F64(v) => to!(v),
            Self::Fixed(v) if to.is_float() => Self::F32(v.to_f32()).cast(to),
            Self::Fixed(v) => Self::I32(v.to_int()).cast(to),
        }
    }

    /// Binary arithmetic. `rhs` must have the same kind, except for shifts,
    /// whose amount is any integer read as `u32` bits.
    pub fn arith(self, op: ArithOp, rhs: Self) -> Result<Self, NumFault> {
        macro_rules! int {
            ($ctor:ident, $a:expr, $b:expr) => {{
                let (a, b) = ($a, $b);
                Self::$ctor(match op {
                    ArithOp::Add => a.wrapping_add(b),
                    ArithOp::Sub => a.wrapping_sub(b),
                    ArithOp::Mul => a.wrapping_mul(b),
                    ArithOp::Div | ArithOp::Rem => {
                        if b == 0 {
                            return Err(NumFault::DivideByZero);
                        }
                        let checked = if op == ArithOp::Div {
                            a.checked_div(b)
                        } else {
                            a.checked_rem(b)
                        };
                        checked.ok_or(NumFault::Overflow)?
                    }
                    ArithOp::And => a & b,
                    ArithOp::Or => a | b,
                    ArithOp::Xor => a ^ b,
                    ArithOp::Shl | ArithOp::Shr => unreachable!(),
                })
            }};
        }
        macro_rules! float {
            ($ctor:ident, $a:expr, $b:expr) => {{
                let (a, b) = ($a, $b);
                Self::$ctor(match op {
                    ArithOp::Add => a + b,
                    ArithOp::Sub => a - b,
                    ArithOp::Mul => a * b,
                    ArithOp::Div => a / b,
                    ArithOp::Rem => a % b,
                    _ => return Err(NumFault::Type),
                })
            }};
        }
        if matches!(op, ArithOp::Shl | ArithOp::Shr) {
            let amount = match rhs {
                Self::I8(v) => v as u32,
                Self::I16(v) => v as u32,
                Self::I32(v) => v as u32,
                Self::I64(v) => v as u32,
                Self::U8(v) => u32::from(v),
                Self::U16(v) => u32::from(v),
                Self::U32(v) => v,
                Self::U64(v) => v as u32,
                _ => return Err(NumFault::Type),
            };
            macro_rules! shift {
                ($ctor:ident, $a:expr) => {
                    Self::$ctor(if op == ArithOp::Shl {
                        $a.wrapping_shl(amount)
                    } else {
                        $a.wrapping_shr(amount)
                    })
                };
            }
            return Ok(match self {
                Self::I8(a) => shift!(I8, a),
                Self::I16(a) => shift!(I16, a),
                Self::I32(a) => shift!(I32, a),
                Self::I64(a) => shift!(I64, a),
                Self::U8(a) => shift!(U8, a),
                Self::U16(a) => shift!(U16, a),
                Self::U32(a) => shift!(U32, a),
                Self::U64(a) => shift!(U64, a),
                _ => return Err(NumFault::Type),
            });
        }
        Ok(match (self, rhs) {
            (Self::I8(a), Self::I8(b)) => int!(I8, a, b),
            (Self::I16(a), Self::I16(b)) => int!(I16, a, b),
            (Self::I32(a), Self::I32(b)) => int!(I32, a, b),
            (Self::I64(a), Self::I64(b)) => int!(I64, a, b),
            (Self::U8(a), Self::U8(b)) => int!(U8, a, b),
            (Self::U16(a), Self::U16(b)) => int!(U16, a, b),
            (Self::U32(a), Self::U32(b)) => int!(U32, a, b),
            (Self::U64(a), Self::U64(b)) => int!(U64, a, b),
            (Self::F32(a), Self::F32(b)) => float!(F32, a, b),
            (Self::F64(a), Self::F64(b)) => float!(F64, a, b),
            (Self::Fixed(a), Self::Fixed(b)) => Self::Fixed(match op {
                // `Fixed`'s own operators; add/sub/neg use the release-mode
                // wrapping result so a debug host cannot panic.
                ArithOp::Add => Fixed::from_bits(a.to_bits().wrapping_add(b.to_bits())),
                ArithOp::Sub => Fixed::from_bits(a.to_bits().wrapping_sub(b.to_bits())),
                ArithOp::Mul => a * b,
                ArithOp::Div if b == Fixed::ZERO => return Err(NumFault::DivideByZero),
                ArithOp::Div => a / b,
                _ => return Err(NumFault::Type),
            }),
            _ => return Err(NumFault::Type),
        })
    }

    pub fn unary(self, op: UnaryOp) -> Result<Self, NumFault> {
        Ok(match (op, self) {
            (UnaryOp::Neg, Self::I8(v)) => Self::I8(v.wrapping_neg()),
            (UnaryOp::Neg, Self::I16(v)) => Self::I16(v.wrapping_neg()),
            (UnaryOp::Neg, Self::I32(v)) => Self::I32(v.wrapping_neg()),
            (UnaryOp::Neg, Self::I64(v)) => Self::I64(v.wrapping_neg()),
            (UnaryOp::Neg, Self::F32(v)) => Self::F32(-v),
            (UnaryOp::Neg, Self::F64(v)) => Self::F64(-v),
            (UnaryOp::Neg, Self::Fixed(v)) => {
                Self::Fixed(Fixed::from_bits(v.to_bits().wrapping_neg()))
            }
            (UnaryOp::Not, Self::I8(v)) => Self::I8(!v),
            (UnaryOp::Not, Self::I16(v)) => Self::I16(!v),
            (UnaryOp::Not, Self::I32(v)) => Self::I32(!v),
            (UnaryOp::Not, Self::I64(v)) => Self::I64(!v),
            (UnaryOp::Not, Self::U8(v)) => Self::U8(!v),
            (UnaryOp::Not, Self::U16(v)) => Self::U16(!v),
            (UnaryOp::Not, Self::U32(v)) => Self::U32(!v),
            (UnaryOp::Not, Self::U64(v)) => Self::U64(!v),
            _ => return Err(NumFault::Type),
        })
    }

    pub fn compare(self, op: CmpOp, rhs: Self) -> Result<bool, NumFault> {
        macro_rules! cmp {
            ($a:expr, $b:expr) => {{
                let (a, b) = ($a, $b);
                match op {
                    CmpOp::Eq => a == b,
                    CmpOp::Ne => a != b,
                    CmpOp::Lt => a < b,
                    CmpOp::Le => a <= b,
                    CmpOp::Gt => a > b,
                    CmpOp::Ge => a >= b,
                }
            }};
        }
        Ok(match (self, rhs) {
            (Self::I8(a), Self::I8(b)) => cmp!(a, b),
            (Self::I16(a), Self::I16(b)) => cmp!(a, b),
            (Self::I32(a), Self::I32(b)) => cmp!(a, b),
            (Self::I64(a), Self::I64(b)) => cmp!(a, b),
            (Self::U8(a), Self::U8(b)) => cmp!(a, b),
            (Self::U16(a), Self::U16(b)) => cmp!(a, b),
            (Self::U32(a), Self::U32(b)) => cmp!(a, b),
            (Self::U64(a), Self::U64(b)) => cmp!(a, b),
            (Self::F32(a), Self::F32(b)) => cmp!(a, b),
            (Self::F64(a), Self::F64(b)) => cmp!(a, b),
            (Self::Fixed(a), Self::Fixed(b)) => cmp!(a, b),
            _ => return Err(NumFault::Type),
        })
    }
}

fn single(out: &mut [Val], val: Val) -> usize {
    out[0] = val;
    1
}

#[cfg(test)]
mod tests {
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
}
