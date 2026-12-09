//! Instruction helpers over the VM's own encoding (`mirvm::format::Op`,
//! `mirvm::num`), plus the numeric kind of THIR types.

pub use mirvm::format::{Inst, Op};
pub use mirvm::num::{ArithOp, CmpOp, NumKind, UnaryOp};

use miril::thir::{FloatTy, IntTy, Ty};

/// Trap codes the compiler assigns (VM ops table §7).
pub mod trap {
    pub const PANIC: u16 = 1;
    pub const UNWRAP_NONE: u16 = 2;
    pub const UNWRAP_ERR: u16 = 3;
    pub const ASSERT: u16 = 4;
    pub const UNREACHABLE: u16 = 5;
    pub const TODO: u16 = 6;
}

/// Numeric kind used by arithmetic, comparison and casts on `ty`.
/// `usize` / `isize` are 32-bit; `bool` and `char` count as `U32`; the native
/// `Fixed` type maps to [`NumKind::Fixed`].
pub fn num_kind(ty: &Ty) -> Option<NumKind> {
    Some(match ty {
        Ty::Int(i) => match i {
            IntTy::I8 => NumKind::I8,
            IntTy::I16 => NumKind::I16,
            IntTy::I32 | IntTy::Isize => NumKind::I32,
            IntTy::I64 => NumKind::I64,
            IntTy::U8 => NumKind::U8,
            IntTy::U16 => NumKind::U16,
            IntTy::U32 | IntTy::Usize => NumKind::U32,
            IntTy::U64 => NumKind::U64,
            IntTy::I128 | IntTy::U128 => return None,
        },
        Ty::Float(FloatTy::F32) => NumKind::F32,
        Ty::Float(FloatTy::F64) => NumKind::F64,
        Ty::Bool | Ty::Char => NumKind::U32,
        Ty::Extern(e) if e.desc.name == "Fixed" => NumKind::Fixed,
        _ => return None,
    })
}

pub fn arith(op: ArithOp, kind: NumKind) -> Inst {
    Inst::new(Op::Arith, ((op as u8) << 4) | kind as u8, 0)
}

pub fn cmp(op: CmpOp, kind: NumKind) -> Inst {
    Inst::new(Op::Cmp, ((op as u8) << 4) | kind as u8, 0)
}

pub fn unary(op: UnaryOp, kind: NumKind) -> Inst {
    Inst::new(Op::Unary, ((op as u8) << 4) | kind as u8, 0)
}

pub fn cast(from: NumKind, to: NumKind) -> Inst {
    Inst::new(Op::Cast, ((from as u8) << 4) | to as u8, 0)
}

pub fn kind_name(kind: NumKind) -> &'static str {
    match kind {
        NumKind::I8 => "i8",
        NumKind::I16 => "i16",
        NumKind::I32 => "i32",
        NumKind::I64 => "i64",
        NumKind::U8 => "u8",
        NumKind::U16 => "u16",
        NumKind::U32 => "u32",
        NumKind::U64 => "u64",
        NumKind::F32 => "f32",
        NumKind::F64 => "f64",
        NumKind::Fixed => "fixed",
    }
}

fn arith_name(raw: u8) -> &'static str {
    match ArithOp::from_u8(raw) {
        Some(ArithOp::Add) => "add",
        Some(ArithOp::Sub) => "sub",
        Some(ArithOp::Mul) => "mul",
        Some(ArithOp::Div) => "div",
        Some(ArithOp::Rem) => "rem",
        Some(ArithOp::And) => "and",
        Some(ArithOp::Or) => "or",
        Some(ArithOp::Xor) => "xor",
        Some(ArithOp::Shl) => "shl",
        Some(ArithOp::Shr) => "shr",
        None => "?",
    }
}

fn cmp_name(raw: u8) -> &'static str {
    match CmpOp::from_u8(raw) {
        Some(CmpOp::Eq) => "eq",
        Some(CmpOp::Ne) => "ne",
        Some(CmpOp::Lt) => "lt",
        Some(CmpOp::Le) => "le",
        Some(CmpOp::Gt) => "gt",
        Some(CmpOp::Ge) => "ge",
        None => "?",
    }
}

fn kind_str(raw: u8) -> &'static str {
    NumKind::from_u8(raw).map_or("?", kind_name)
}

/// One-line text of an instruction (without constant-pool lookups).
pub fn inst_text(inst: Inst) -> String {
    let (aux, imm) = (inst.aux, inst.imm);
    match inst.op {
        Op::Arith => format!("Arith {} {}", arith_name(aux >> 4), kind_str(aux & 15)),
        Op::Cmp => format!("Cmp {} {}", cmp_name(aux >> 4), kind_str(aux & 15)),
        Op::Unary => format!(
            "Unary {} {}",
            if aux >> 4 == 0 { "neg" } else { "not" },
            kind_str(aux & 15)
        ),
        Op::Cast => format!("Cast {} -> {}", kind_str(aux >> 4), kind_str(aux & 15)),
        Op::LoadLocal | Op::StoreLocal => format!("{:?} @{aux}", inst.op),
        Op::LoadSlots | Op::StoreSlots | Op::ConstLoad | Op::RefLoad | Op::RefStore => {
            format!("{:?} {aux} @{imm}", inst.op)
        }
        Op::IndexRef => format!("IndexRef elem={aux} len={imm}"),
        Op::IndexRefDyn => format!("IndexRefDyn elem={aux}"),
        Op::CallIndirect => format!("CallIndirect params={aux} rets={imm}"),
        Op::PushSmallI32 => format!("PushSmallI32 {}", imm as i16),
        Op::DupSlots | Op::PopSlots => format!("{:?} {aux}", inst.op),
        Op::Jump
        | Op::JumpIfFalse
        | Op::JumpIfTrue
        | Op::CallN
        | Op::PushFn
        | Op::NativeCall
        | Op::Trap
        | Op::LocalRef
        | Op::ConstRef
        | Op::Switch
        | Op::CaseTarget
        | Op::PushConst => format!("{:?} {imm}", inst.op),
        _ if aux == 0 && imm == 0 => format!("{:?}", inst.op),
        _ => format!("{:?} {aux} {imm}", inst.op),
    }
}
