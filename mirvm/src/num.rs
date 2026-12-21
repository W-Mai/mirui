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
#[path = "../tests/unit/num.rs"]
mod tests;
