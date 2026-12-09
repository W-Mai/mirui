//! Load-time predecoded bytecode and superinstruction fusion for `mirvm`.
//!
//! Converts verified `.mrvm` function bytecode into compact 8-byte [`FastInst`]
//! words once at module load / hot-reload time. Zero `unsafe`, `#![no_std]`
//! compatible, and preserves bit-exact fuel accounting and trap PCs via the
//! per-instruction [`FastFn::orig_pc`] table.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::format::{FunctionFlags, Inst, ModuleView, Op};
use crate::num::{ArithOp, CmpOp, NumKind};
use crate::val::{RefRegion, Val, ValTag};

/// Dense opcode constants for [`FastInst::op`] (`0..=52`), kept contiguous so
/// the interpreter dispatch compiles to a single compact jump table.
pub(crate) mod op {
    pub const NOP: u8 = 0;
    /// Push a predecoded `Val { tag: a, aux: 0, flags: b, data: c }`.
    pub const PUSH_VAL: u8 = 1;
    /// Fallback for constants with `aux != 0`: `b = const_idx`.
    pub const PUSH_CONST: u8 = 2;
    pub const POP: u8 = 3;
    pub const DUP: u8 = 4;
    /// `b = local_slot`.
    pub const LOAD_LOCAL: u8 = 5;
    /// `b = local_slot`.
    pub const STORE_LOCAL: u8 = 6;
    /// `a = count, b = local_offset`.
    pub const LOAD_SLOTS: u8 = 7;
    /// `a = count, b = local_offset`.
    pub const STORE_SLOTS: u8 = 8;
    pub const NOT: u8 = 9;
    /// `b = target_fast_pc`.
    pub const JUMP: u8 = 10;
    /// `b = target_fast_pc`.
    pub const JUMP_IF_FALSE: u8 = 11;
    /// `b = target_fast_pc`.
    pub const JUMP_IF_TRUE: u8 = 12;
    /// `b = cases, c = switch_targets offset`.
    pub const SWITCH: u8 = 13;
    /// `a = ArithOp << 4 | NumKind`.
    pub const ARITH: u8 = 14;
    /// `a = CmpOp << 4 | NumKind`.
    pub const CMP: u8 = 15;
    /// `a = UnaryOp << 4 | NumKind`.
    pub const UNARY: u8 = 16;
    /// `a = from << 4 | to`.
    pub const CAST: u8 = 17;
    /// `b = local_offset`.
    pub const LOCAL_REF: u8 = 18;
    /// `a = count, b = slot_offset`.
    pub const REF_LOAD: u8 = 19;
    /// `a = count, b = slot_offset`.
    pub const REF_STORE: u8 = 20;
    /// `a = elem_slots, b = len`.
    pub const INDEX_REF: u8 = 21;
    /// `a = elem_slots`.
    pub const INDEX_REF_DYN: u8 = 22;
    /// `a = argc, b = fn_idx`.
    pub const CALL: u8 = 23;
    /// `b = fn_idx, c = param_slots`.
    pub const CALL_N: u8 = 24;
    /// `a = param_slots, b = ret_slots`.
    pub const CALL_INDIRECT: u8 = 25;
    pub const RETURN: u8 = 26;
    pub const RETURN_VAL: u8 = 27;
    pub const RET: u8 = 28;
    /// Raw 4-byte MRVM instruction packed LE in `c` (`raw_op | aux<<8 | imm<<16`).
    pub const COLD: u8 = 29;

    // --- Superinstructions (30..=52) ---

    /// `local[a] = i32(local[a]).wrapping_add(c as i32)` (4 -> 1).
    pub const INC_LOCAL_I32: u8 = 30;
    /// `local[a] = u32(local[a]).wrapping_add(c)` (4 -> 1).
    pub const INC_LOCAL_U32: u8 = 31;
    /// `Cmp(a: op<<4|kind) + JumpIfFalse(b: target)` (2 -> 1).
    pub const CMP_JF: u8 = 32;
    /// `Cmp(a: op<<4|kind) + JumpIfTrue(b: target)` (2 -> 1).
    pub const CMP_JT: u8 = 33;
    /// `LoadLocal(c & 0xffff) + LoadLocal(c >> 16) + Cmp(a: op<<4|kind) + JumpIfFalse(b: target)` (4 -> 1).
    pub const CMP_LOC_LOC_JF: u8 = 34;
    /// `PushI32(c) + Cmp(a: op, I32) + JumpIfFalse(b: target)` (3 -> 1).
    pub const CMP_STK_IMM_JF_I32: u8 = 35;
    /// `LoadLocal(c as u16) + Cmp(a: op<<4|kind) + JumpIfFalse(b: target)` (3 -> 1).
    pub const CMP_STK_LOC_JF: u8 = 36;
    /// `LoadLocal(a) + PushI32(c) + Cmp(Eq..Ge, I32) + JumpIfFalse(b: target)` (4 -> 1).
    pub const CMP_LOC_IMM_JF_I32_EQ: u8 = 37;
    pub const CMP_LOC_IMM_JF_I32_NE: u8 = 38;
    pub const CMP_LOC_IMM_JF_I32_LT: u8 = 39;
    pub const CMP_LOC_IMM_JF_I32_LE: u8 = 40;
    pub const CMP_LOC_IMM_JF_I32_GT: u8 = 41;
    pub const CMP_LOC_IMM_JF_I32_GE: u8 = 42;
    /// `LoadLocal(a) + PushU32(c) + Cmp(Lt/Le, U32) + JumpIfFalse(b: target)` (4 -> 1).
    pub const CMP_LOC_IMM_JF_U32_LT: u8 = 43;
    pub const CMP_LOC_IMM_JF_U32_LE: u8 = 44;
    /// `LoadLocal(c & 0xffff) + LoadLocal(c >> 16) + Arith(a: op<<4|kind) + StoreLocal(b: dst)` (4 -> 1).
    pub const ARITH_LOC_LOC_TO_LOC: u8 = 45;
    /// `LoadLocal(b) + LoadLocal(c as u16) + Arith(a: op<<4|kind)` (3 -> 1).
    pub const ARITH_LOC_LOC: u8 = 46;
    /// `LoadLocal(b) + PushI32(c) + Arith(a: op, I32)` (3 -> 1).
    pub const ARITH_LOC_IMM_I32: u8 = 47;
    /// `LoadLocal(b) + PushFixed(c) + Arith(a: op, Fixed)` (3 -> 1).
    pub const ARITH_LOC_IMM_FIXED: u8 = 48;
    /// `PushI32(c) + Arith(a: op, I32)` (2 -> 1).
    pub const ARITH_STK_IMM_I32: u8 = 49;
    /// `LoadLocal(b) + Arith(a: op<<4|kind)` (2 -> 1).
    pub const ARITH_STK_LOC: u8 = 50;
    /// `LocalRef(b: arr) + LoadLocal(a: idx) + IndexRef(1, c: len) + RefLoad(1, 0)` (4 -> 1).
    pub const LOAD_LOCAL_ARR1: u8 = 51;
    /// `LocalRef(b: arr) + LoadLocal(a: idx) + IndexRef(1, c: len)` (3 -> 1).
    pub const INDEX_LOCAL_ARR1: u8 = 52;
}

/// Strictly 8-byte predecoded instruction word.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct FastInst {
    pub(crate) op: u8,
    pub(crate) a: u8,
    pub(crate) b: u16,
    pub(crate) c: u32,
}

const _: () = assert!(core::mem::size_of::<FastInst>() == 8);

impl FastInst {
    #[inline(always)]
    const fn new(op: u8, a: u8, b: u16, c: u32) -> Self {
        Self { op, a, b, c }
    }

    #[inline(always)]
    const fn push_val(val: Val) -> Self {
        Self {
            op: op::PUSH_VAL,
            a: val.tag,
            b: val.flags,
            c: val.data,
        }
    }

    #[inline(always)]
    const fn cold(bytes: [u8; 4]) -> Self {
        Self {
            op: op::COLD,
            a: 0,
            b: 0,
            c: u32::from_le_bytes(bytes),
        }
    }
}

/// Predecoded representation of one verified MRVM function.
#[derive(Debug)]
pub(crate) struct FastFn {
    pub(crate) code: Box<[FastInst]>,
    /// Original MRVM instruction index for each [`FastInst`], plus a trailing
    /// sentinel equal to the original instruction count (`orig_pc.len() == code.len() + 1`).
    pub(crate) orig_pc: Box<[u16]>,
    /// Pre-resolved `fast_pc` jump targets for every `Switch` table in this function.
    pub(crate) switch_targets: Box<[u16]>,
    pub(crate) local_slots: u16,
    pub(crate) max_stack: u16,
    pub(crate) param_slots: u16,
    pub(crate) ret_slots: u16,
    pub(crate) scoped: bool,
}

/// Compile every function in `view` into its predecoded [`FastFn`].
pub(crate) fn compile_module(view: ModuleView<'_>) -> Box<[FastFn]> {
    let fn_count = view.function_count();
    let mut fns = Vec::with_capacity(usize::from(fn_count));
    for idx in 0..fn_count {
        fns.push(compile_function(view, idx));
    }
    fns.into_boxed_slice()
}

fn compile_function(view: ModuleView<'_>, fn_idx: u16) -> FastFn {
    let Some(hdr) = view.get_function(fn_idx) else {
        return FastFn {
            code: Box::new([]),
            orig_pc: Box::new([0]),
            switch_targets: Box::new([]),
            local_slots: 0,
            max_stack: 0,
            param_slots: 0,
            ret_slots: 0,
            scoped: false,
        };
    };
    let raw_code = view.function_code(hdr).unwrap_or(&[]);
    let inst_count = raw_code.len() / 4;
    let scoped = hdr.flags.contains(FunctionFlags::SCOPED_STRINGS);

    let mut raw_bytes: Vec<[u8; 4]> = Vec::with_capacity(inst_count);
    let mut insts: Vec<Option<Inst>> = Vec::with_capacity(inst_count);
    let mut is_target = vec![false; inst_count];
    for i in 0..inst_count {
        let off = i * 4;
        let b = [
            raw_code[off],
            raw_code[off + 1],
            raw_code[off + 2],
            raw_code[off + 3],
        ];
        let decoded = Inst::from_bytes(b);
        if let Some(inst) = decoded
            && matches!(
                inst.op,
                Op::Jump | Op::JumpIfFalse | Op::JumpIfTrue | Op::CaseTarget
            )
        {
            let t = usize::from(inst.imm);
            if t < inst_count {
                is_target[t] = true;
            }
        }
        raw_bytes.push(b);
        insts.push(decoded);
    }

    let mut fast_code: Vec<FastInst> = Vec::with_capacity(inst_count);
    let mut orig_pc: Vec<u16> = Vec::with_capacity(inst_count + 1);
    let mut orig_to_fast: Vec<u16> = vec![0; inst_count + 1];
    let mut switch_targets_orig: Vec<u16> = Vec::new();
    let local_slots = hdr.local_slots;

    let mut i = 0usize;
    while i < inst_count {
        let fast_idx = fast_code.len() as u16;
        orig_to_fast[i] = fast_idx;
        orig_pc.push(i as u16);

        if let Some((fused, consumed)) =
            try_fuse(view, local_slots, &insts, &is_target, i, inst_count)
        {
            fast_code.push(fused);
            for k in 1..consumed {
                orig_to_fast[i + k] = fast_idx;
            }
            i += consumed;
            continue;
        }

        let Some(inst) = insts[i] else {
            fast_code.push(FastInst::cold(raw_bytes[i]));
            i += 1;
            continue;
        };

        match inst.op {
            Op::Nop | Op::QueryWith | Op::QueryWithout => {
                fast_code.push(FastInst::new(op::NOP, 0, 0, 0));
                i += 1;
            }
            Op::PushUnit => {
                fast_code.push(FastInst::push_val(Val::UNIT));
                i += 1;
            }
            Op::PushTrue => {
                fast_code.push(FastInst::push_val(Val::bool(true)));
                i += 1;
            }
            Op::PushFalse => {
                fast_code.push(FastInst::push_val(Val::bool(false)));
                i += 1;
            }
            Op::PushNone => {
                fast_code.push(FastInst::push_val(Val::NONE));
                i += 1;
            }
            Op::PushSmallI32 => {
                fast_code.push(FastInst::push_val(Val::i32(i32::from(inst.imm as i16))));
                i += 1;
            }
            Op::PushFn => {
                fast_code.push(FastInst::push_val(Val::fn_ref(inst.imm)));
                i += 1;
            }
            Op::PushConst => {
                if let Some(val) = view.get_const(inst.imm)
                    && val.aux == 0
                {
                    fast_code.push(FastInst::push_val(val));
                } else {
                    fast_code.push(FastInst::new(op::PUSH_CONST, 0, inst.imm, 0));
                }
                i += 1;
            }
            Op::Pop => {
                fast_code.push(FastInst::new(op::POP, 0, 0, 0));
                i += 1;
            }
            Op::Dup => {
                fast_code.push(FastInst::new(op::DUP, 0, 0, 0));
                i += 1;
            }
            Op::LoadLocal => {
                fast_code.push(FastInst::new(op::LOAD_LOCAL, 0, u16::from(inst.aux), 0));
                i += 1;
            }
            Op::StoreLocal => {
                fast_code.push(FastInst::new(op::STORE_LOCAL, 0, u16::from(inst.aux), 0));
                i += 1;
            }
            Op::LoadSlots => {
                if inst.aux == 1 && inst.imm < local_slots {
                    fast_code.push(FastInst::new(op::LOAD_LOCAL, 0, inst.imm, 0));
                } else {
                    fast_code.push(FastInst::new(op::LOAD_SLOTS, inst.aux, inst.imm, 0));
                }
                i += 1;
            }
            Op::StoreSlots => {
                if inst.aux == 1 && inst.imm < local_slots {
                    fast_code.push(FastInst::new(op::STORE_LOCAL, 0, inst.imm, 0));
                } else {
                    fast_code.push(FastInst::new(op::STORE_SLOTS, inst.aux, inst.imm, 0));
                }
                i += 1;
            }
            Op::PopSlots if inst.aux == 1 => {
                fast_code.push(FastInst::new(op::POP, 0, 0, 0));
                i += 1;
            }
            Op::DupSlots if inst.aux == 1 => {
                fast_code.push(FastInst::new(op::DUP, 0, 0, 0));
                i += 1;
            }
            Op::Not => {
                fast_code.push(FastInst::new(op::NOT, 0, 0, 0));
                i += 1;
            }
            Op::Jump => {
                fast_code.push(FastInst::new(op::JUMP, 0, inst.imm, 0));
                i += 1;
            }
            Op::JumpIfFalse => {
                fast_code.push(FastInst::new(op::JUMP_IF_FALSE, 0, inst.imm, 0));
                i += 1;
            }
            Op::JumpIfTrue => {
                fast_code.push(FastInst::new(op::JUMP_IF_TRUE, 0, inst.imm, 0));
                i += 1;
            }
            Op::Switch => {
                let cases = inst.imm;
                let table_len = usize::from(cases) + 1;
                let can_inline = i + 1 + table_len <= inst_count
                    && (0..table_len)
                        .all(|k| insts[i + 1 + k].is_some_and(|entry| entry.op == Op::CaseTarget));
                if can_inline {
                    let table_off = switch_targets_orig.len() as u32;
                    for k in 0..table_len {
                        let target = insts[i + 1 + k].expect("checked CaseTarget").imm;
                        switch_targets_orig.push(target);
                        orig_to_fast[i + 1 + k] = fast_idx;
                    }
                    fast_code.push(FastInst::new(op::SWITCH, 0, cases, table_off));
                    i += 1 + table_len;
                } else {
                    fast_code.push(FastInst::cold(raw_bytes[i]));
                    i += 1;
                }
            }
            Op::Arith => {
                fast_code.push(FastInst::new(op::ARITH, inst.aux, 0, 0));
                i += 1;
            }
            Op::Cmp => {
                fast_code.push(FastInst::new(op::CMP, inst.aux, 0, 0));
                i += 1;
            }
            Op::Unary => {
                fast_code.push(FastInst::new(op::UNARY, inst.aux, 0, 0));
                i += 1;
            }
            Op::Cast => {
                fast_code.push(FastInst::new(op::CAST, inst.aux, 0, 0));
                i += 1;
            }
            Op::LocalRef => {
                fast_code.push(FastInst::new(op::LOCAL_REF, 0, inst.imm, 0));
                i += 1;
            }
            Op::RefLoad => {
                fast_code.push(FastInst::new(op::REF_LOAD, inst.aux, inst.imm, 0));
                i += 1;
            }
            Op::RefStore => {
                fast_code.push(FastInst::new(op::REF_STORE, inst.aux, inst.imm, 0));
                i += 1;
            }
            Op::IndexRef => {
                fast_code.push(FastInst::new(op::INDEX_REF, inst.aux, inst.imm, 0));
                i += 1;
            }
            Op::IndexRefDyn => {
                fast_code.push(FastInst::new(op::INDEX_REF_DYN, inst.aux, 0, 0));
                i += 1;
            }
            Op::Call => {
                fast_code.push(FastInst::new(op::CALL, inst.aux, inst.imm, 0));
                i += 1;
            }
            Op::CallN => {
                let param_slots = view
                    .get_function(inst.imm)
                    .map_or(u32::MAX, |callee| u32::from(callee.param_slots));
                fast_code.push(FastInst::new(op::CALL_N, 0, inst.imm, param_slots));
                i += 1;
            }
            Op::CallIndirect => {
                fast_code.push(FastInst::new(op::CALL_INDIRECT, inst.aux, inst.imm, 0));
                i += 1;
            }
            Op::Return => {
                fast_code.push(FastInst::new(op::RETURN, 0, 0, 0));
                i += 1;
            }
            Op::ReturnVal => {
                fast_code.push(FastInst::new(op::RETURN_VAL, 0, 0, 0));
                i += 1;
            }
            Op::Ret => {
                fast_code.push(FastInst::new(op::RET, 0, 0, 0));
                i += 1;
            }
            Op::ConstRef => {
                // ConstRef carries RefRegion::Const in `aux`; encode via COLD/exec_data or PushConst?
                // Keep ConstRef as COLD unless needed, or handle directly via `RefRegion::Const`!
                let _ = RefRegion::Const;
                fast_code.push(FastInst::cold(raw_bytes[i]));
                i += 1;
            }
            _ => {
                fast_code.push(FastInst::cold(raw_bytes[i]));
                i += 1;
            }
        }
    }

    let fast_len = fast_code.len() as u16;
    orig_to_fast[inst_count] = fast_len;
    orig_pc.push(inst_count as u16);

    // Remap all jump targets from original MRVM PC to `fast_pc`.
    let remap = |orig: u16| -> u16 {
        orig_to_fast
            .get(usize::from(orig))
            .copied()
            .unwrap_or(fast_len)
    };
    for inst in &mut fast_code {
        if matches!(
            inst.op,
            op::JUMP
                | op::JUMP_IF_FALSE
                | op::JUMP_IF_TRUE
                | op::CMP_JF
                | op::CMP_JT
                | op::CMP_LOC_LOC_JF
                | op::CMP_STK_IMM_JF_I32
                | op::CMP_STK_LOC_JF
                | op::CMP_LOC_IMM_JF_I32_EQ
                | op::CMP_LOC_IMM_JF_I32_NE
                | op::CMP_LOC_IMM_JF_I32_LT
                | op::CMP_LOC_IMM_JF_I32_LE
                | op::CMP_LOC_IMM_JF_I32_GT
                | op::CMP_LOC_IMM_JF_I32_GE
                | op::CMP_LOC_IMM_JF_U32_LT
                | op::CMP_LOC_IMM_JF_U32_LE
        ) {
            inst.b = remap(inst.b);
        }
    }
    let switch_targets: Box<[u16]> = switch_targets_orig.into_iter().map(remap).collect();

    FastFn {
        code: fast_code.into_boxed_slice(),
        orig_pc: orig_pc.into_boxed_slice(),
        switch_targets,
        local_slots: hdr.local_slots,
        max_stack: hdr.max_stack,
        param_slots: hdr.param_slots,
        ret_slots: hdr.ret_slots,
        scoped,
    }
}

#[inline]
fn load_local_slot(inst: Inst, local_slots: u16) -> Option<u16> {
    let slot = match inst.op {
        Op::LoadLocal => u16::from(inst.aux),
        Op::LoadSlots if inst.aux == 1 => inst.imm,
        _ => return None,
    };
    (slot < local_slots).then_some(slot)
}

#[inline]
fn store_local_slot(inst: Inst, local_slots: u16) -> Option<u16> {
    let slot = match inst.op {
        Op::StoreLocal => u16::from(inst.aux),
        Op::StoreSlots if inst.aux == 1 => inst.imm,
        _ => return None,
    };
    (slot < local_slots).then_some(slot)
}

#[inline]
fn push_i32_imm(view: ModuleView<'_>, inst: Inst) -> Option<i32> {
    match inst.op {
        Op::PushSmallI32 => Some(i32::from(inst.imm as i16)),
        Op::PushConst => view
            .get_const(inst.imm)
            .filter(|v| v.tag == ValTag::I32 as u8)
            .map(|v| v.data as i32),
        _ => None,
    }
}

#[inline]
fn push_u32_imm(view: ModuleView<'_>, inst: Inst) -> Option<u32> {
    match inst.op {
        Op::PushConst => view
            .get_const(inst.imm)
            .filter(|v| v.tag == ValTag::U32 as u8)
            .map(|v| v.data),
        _ => None,
    }
}

#[inline]
fn push_fixed_imm(view: ModuleView<'_>, inst: Inst) -> Option<i32> {
    match inst.op {
        Op::PushConst => view
            .get_const(inst.imm)
            .filter(|v| v.tag == ValTag::Fixed as u8)
            .map(|v| v.data as i32),
        _ => None,
    }
}

#[inline]
fn is_hot_num_kind(kind: u8) -> bool {
    kind == NumKind::I32 as u8 || kind == NumKind::U32 as u8 || kind == NumKind::Fixed as u8
}

#[inline]
fn is_hot_arith(aux: u8) -> bool {
    let sub = aux >> 4;
    let kind = aux & 0x0f;
    match kind {
        k if k == NumKind::I32 as u8 || k == NumKind::U32 as u8 => sub <= ArithOp::Shr as u8,
        k if k == NumKind::Fixed as u8 => sub <= ArithOp::Div as u8,
        _ => false,
    }
}

#[inline]
fn is_hot_cmp(aux: u8) -> bool {
    let sub = aux >> 4;
    let kind = aux & 0x0f;
    is_hot_num_kind(kind) && sub <= CmpOp::Ge as u8
}

/// Attempt to fuse 2–4 instructions starting at `i` into one [`FastInst`].
/// Never fuses across any jump target (`is_target[i + k]` must be `false` for `k >= 1`).
fn try_fuse(
    view: ModuleView<'_>,
    local_slots: u16,
    insts: &[Option<Inst>],
    is_target: &[bool],
    i: usize,
    n: usize,
) -> Option<(FastInst, usize)> {
    let i0 = insts[i]?;

    // Check 4-instruction patterns first (longest match wins).
    if i + 3 < n && !is_target[i + 1] && !is_target[i + 2] && !is_target[i + 3] {
        if let (Some(i1), Some(i2), Some(i3)) = (insts[i + 1], insts[i + 2], insts[i + 3]) {
            // 1. LoadLocal(x) + PushI32/U32(k) + Arith(Add/Sub) + StoreLocal(x) -> IncLocal
            if let (Some(src), Some(dst)) = (
                load_local_slot(i0, local_slots),
                store_local_slot(i3, local_slots),
            ) && src == dst
                && src <= u16::from(u8::MAX)
                && i2.op == Op::Arith
            {
                let sub = i2.aux >> 4;
                let kind = i2.aux & 0x0f;
                if kind == NumKind::I32 as u8
                    && (sub == ArithOp::Add as u8 || sub == ArithOp::Sub as u8)
                    && let Some(k) = push_i32_imm(view, i1)
                {
                    let delta = if sub == ArithOp::Add as u8 {
                        k
                    } else {
                        k.wrapping_neg()
                    };
                    return Some((
                        FastInst::new(op::INC_LOCAL_I32, src as u8, 0, delta as u32),
                        4,
                    ));
                }
                if kind == NumKind::U32 as u8
                    && (sub == ArithOp::Add as u8 || sub == ArithOp::Sub as u8)
                    && let Some(k) = push_u32_imm(view, i1)
                {
                    let delta = if sub == ArithOp::Add as u8 {
                        k
                    } else {
                        k.wrapping_neg()
                    };
                    return Some((FastInst::new(op::INC_LOCAL_U32, src as u8, 0, delta), 4));
                }
            }

            // 2. LoadLocal(x) + LoadLocal(y) + Cmp(hot) + JumpIfFalse(t)
            if let (Some(x), Some(y)) = (
                load_local_slot(i0, local_slots),
                load_local_slot(i1, local_slots),
            ) && i2.op == Op::Cmp
                && is_hot_cmp(i2.aux)
                && i3.op == Op::JumpIfFalse
            {
                let packed = u32::from(x) | (u32::from(y) << 16);
                return Some((FastInst::new(op::CMP_LOC_LOC_JF, i2.aux, i3.imm, packed), 4));
            }

            // 3. LoadLocal(x) + PushI32/U32(k) + Cmp + JumpIfFalse(t)
            if let Some(x) = load_local_slot(i0, local_slots)
                && x <= u16::from(u8::MAX)
                && i2.op == Op::Cmp
                && i3.op == Op::JumpIfFalse
            {
                let sub = i2.aux >> 4;
                let kind = i2.aux & 0x0f;
                if kind == NumKind::I32 as u8
                    && let Some(k) = push_i32_imm(view, i1)
                {
                    let fop = match sub {
                        0 => Some(op::CMP_LOC_IMM_JF_I32_EQ),
                        1 => Some(op::CMP_LOC_IMM_JF_I32_NE),
                        2 => Some(op::CMP_LOC_IMM_JF_I32_LT),
                        3 => Some(op::CMP_LOC_IMM_JF_I32_LE),
                        4 => Some(op::CMP_LOC_IMM_JF_I32_GT),
                        5 => Some(op::CMP_LOC_IMM_JF_I32_GE),
                        _ => None,
                    };
                    if let Some(fop) = fop {
                        return Some((FastInst::new(fop, x as u8, i3.imm, k as u32), 4));
                    }
                }
                if kind == NumKind::U32 as u8
                    && let Some(k) = push_u32_imm(view, i1)
                {
                    let fop = match sub {
                        2 => Some(op::CMP_LOC_IMM_JF_U32_LT),
                        3 => Some(op::CMP_LOC_IMM_JF_U32_LE),
                        _ => None,
                    };
                    if let Some(fop) = fop {
                        return Some((FastInst::new(fop, x as u8, i3.imm, k), 4));
                    }
                }
            }

            // 4. LoadLocal(x) + LoadLocal(y) + Arith(hot) + StoreLocal(dst)
            if let (Some(x), Some(y), Some(dst)) = (
                load_local_slot(i0, local_slots),
                load_local_slot(i1, local_slots),
                store_local_slot(i3, local_slots),
            ) && i2.op == Op::Arith
                && is_hot_arith(i2.aux)
            {
                let packed = u32::from(x) | (u32::from(y) << 16);
                return Some((
                    FastInst::new(op::ARITH_LOC_LOC_TO_LOC, i2.aux, dst, packed),
                    4,
                ));
            }

            // 5. LocalRef(arr) + LoadLocal(idx) + IndexRef(elem=1, len) + RefLoad(1, 0)
            if i0.op == Op::LocalRef
                && let Some(idx) = load_local_slot(i1, local_slots)
                && idx <= u16::from(u8::MAX)
                && i2.op == Op::IndexRef
                && i2.aux == 1
                && i3.op == Op::RefLoad
                && i3.aux == 1
                && i3.imm == 0
            {
                return Some((
                    FastInst::new(op::LOAD_LOCAL_ARR1, idx as u8, i0.imm, u32::from(i2.imm)),
                    4,
                ));
            }
        }
    }

    // Check 3-instruction patterns.
    if i + 2 < n && !is_target[i + 1] && !is_target[i + 2] {
        if let (Some(i1), Some(i2)) = (insts[i + 1], insts[i + 2]) {
            // 6. PushI32(k) + Cmp(I32) + JumpIfFalse(t)
            if let Some(k) = push_i32_imm(view, i0)
                && i1.op == Op::Cmp
                && (i1.aux & 0x0f) == NumKind::I32 as u8
                && (i1.aux >> 4) <= CmpOp::Ge as u8
                && i2.op == Op::JumpIfFalse
            {
                return Some((
                    FastInst::new(op::CMP_STK_IMM_JF_I32, i1.aux >> 4, i2.imm, k as u32),
                    3,
                ));
            }

            // 7. LoadLocal(y) + Cmp(hot) + JumpIfFalse(t) (stack_top cmp local[y])
            if let Some(y) = load_local_slot(i0, local_slots)
                && i1.op == Op::Cmp
                && is_hot_cmp(i1.aux)
                && i2.op == Op::JumpIfFalse
            {
                return Some((
                    FastInst::new(op::CMP_STK_LOC_JF, i1.aux, i2.imm, u32::from(y)),
                    3,
                ));
            }

            // 8. LoadLocal(x) + LoadLocal(y) + Arith(hot)
            if let (Some(x), Some(y)) = (
                load_local_slot(i0, local_slots),
                load_local_slot(i1, local_slots),
            ) && i2.op == Op::Arith
                && is_hot_arith(i2.aux)
            {
                return Some((FastInst::new(op::ARITH_LOC_LOC, i2.aux, x, u32::from(y)), 3));
            }

            // 9. LoadLocal(x) + PushI32(k) + Arith(I32)
            if let Some(x) = load_local_slot(i0, local_slots)
                && let Some(k) = push_i32_imm(view, i1)
                && i2.op == Op::Arith
                && (i2.aux & 0x0f) == NumKind::I32 as u8
                && (i2.aux >> 4) <= ArithOp::Shr as u8
            {
                return Some((
                    FastInst::new(op::ARITH_LOC_IMM_I32, i2.aux >> 4, x, k as u32),
                    3,
                ));
            }

            // 10. LoadLocal(x) + PushFixed(k) + Arith(Fixed)
            if let Some(x) = load_local_slot(i0, local_slots)
                && let Some(k) = push_fixed_imm(view, i1)
                && i2.op == Op::Arith
                && (i2.aux & 0x0f) == NumKind::Fixed as u8
                && (i2.aux >> 4) <= ArithOp::Div as u8
            {
                return Some((
                    FastInst::new(op::ARITH_LOC_IMM_FIXED, i2.aux >> 4, x, k as u32),
                    3,
                ));
            }

            // 11. LocalRef(arr) + LoadLocal(idx) + IndexRef(elem=1, len)
            if i0.op == Op::LocalRef
                && let Some(idx) = load_local_slot(i1, local_slots)
                && idx <= u16::from(u8::MAX)
                && i2.op == Op::IndexRef
                && i2.aux == 1
            {
                return Some((
                    FastInst::new(op::INDEX_LOCAL_ARR1, idx as u8, i0.imm, u32::from(i2.imm)),
                    3,
                ));
            }
        }
    }

    // Check 2-instruction patterns.
    if i + 1 < n && !is_target[i + 1] {
        if let Some(i1) = insts[i + 1] {
            // 12. Cmp(hot) + JumpIfFalse/JumpIfTrue
            if i0.op == Op::Cmp && is_hot_cmp(i0.aux) {
                if i1.op == Op::JumpIfFalse {
                    return Some((FastInst::new(op::CMP_JF, i0.aux, i1.imm, 0), 2));
                }
                if i1.op == Op::JumpIfTrue {
                    return Some((FastInst::new(op::CMP_JT, i0.aux, i1.imm, 0), 2));
                }
            }

            // 13. PushI32(k) + Arith(I32)
            if let Some(k) = push_i32_imm(view, i0)
                && i1.op == Op::Arith
                && (i1.aux & 0x0f) == NumKind::I32 as u8
                && (i1.aux >> 4) <= ArithOp::Shr as u8
            {
                return Some((
                    FastInst::new(op::ARITH_STK_IMM_I32, i1.aux >> 4, 0, k as u32),
                    2,
                ));
            }

            // 14. LoadLocal(y) + Arith(hot)
            if let Some(y) = load_local_slot(i0, local_slots)
                && i1.op == Op::Arith
                && is_hot_arith(i1.aux)
            {
                return Some((FastInst::new(op::ARITH_STK_LOC, i1.aux, y, 0), 2));
            }
        }
    }

    None
}
