//! Local bytecode peephole optimizer for MRVM slot-model functions.
//!
//! Runs after instruction emission on a single function's `Vec<Inst>` without
//! changing the `.mrvm` wire format, frame slot layout, or maximum stack depth.
//!
//! Transformations (all verified to never increase stack depth or disturb
//! `Switch` / `CaseTarget` tables or `QueryOpen` / `QueryWith` / `QueryWithout`
//! descriptor sequences):
//! - Canonicalize 1-slot `LoadSlots`/`StoreSlots`/`PopSlots`/`DupSlots` to
//!   `LoadLocal`/`StoreLocal`/`Pop`/`Dup`.
//! - Jump-to-jump threading (including `Switch` `CaseTarget` entries) and
//!   fallthrough `Jump(next)` elimination.
//! - Branch polarity folding (`Not + JumpIfFalse/True`, `Not + Not`, constant
//!   `PushTrue/PushFalse + JumpIfFalse/True`).
//! - Dead pure 1-slot push + `Pop` elimination.
//! - Single-use non-aliased temp elimination (`StoreLocal(x) + LoadLocal(x)`)
//!   and unread non-aliased local store → `Pop`.
//! - `Nop` compaction with full jump/switch target remapping.

use super::ops::{Inst, Op};

/// Run peephole optimizations on `code` in place.
///
/// `local_slots` is the function's frame slot count; `param_slots` are pinned
/// because callers pre-populate them. `slot_ranges` lists `(start, len)`
/// allocations for locals/temps so `LocalRef(o)` pins only the owning
/// aggregate range instead of every slot after `o`.
pub(super) fn optimize(
    code: &mut Vec<Inst>,
    local_slots: u16,
    param_slots: u16,
    slot_ranges: &[(u16, u16)],
) {
    if code.is_empty() {
        return;
    }

    // First canonicalize any 1-slot bulk ops emitted by helper paths.
    canonicalize_single_slot_ops(code);

    let mut protected = vec![false; code.len()];
    mark_protected(code, &mut protected);

    // Fixed-point local rewrites (bounded to avoid pathological loops).
    let mut changed = true;
    let mut pass = 0u8;
    while changed && pass < 4 {
        changed = false;
        pass += 1;

        let is_target = collect_targets(code);

        // 1. Thread jumps through Nop / unconditional Jump chains.
        changed |= thread_jumps(code, &protected);

        // 2. Eliminate CFG-unreachable instructions (e.g. jumps made dead by threading).
        changed |= eliminate_unreachable(code, &mut protected);

        // 3. Eliminate fallthrough Jumps to the next non-Nop instruction.
        changed |= eliminate_fallthrough_jumps(code, &protected);

        // 4. Local 2-instruction algebraic & control-flow folds.
        changed |= fold_pairs(code, &protected, &is_target);

        // 5. Temp local Store+Load & unread-local Store -> Pop elimination.
        changed |= optimize_locals(
            code,
            local_slots,
            param_slots,
            slot_ranges,
            &protected,
            &is_target,
        );
    }

    // Compact away non-protected Nops and remap all jump/switch targets.
    compact_nops(code, &protected);
}

fn canonicalize_single_slot_ops(code: &mut [Inst]) {
    for inst in code.iter_mut() {
        match inst.op {
            Op::LoadSlots if inst.aux == 1 && inst.imm <= u16::from(u8::MAX) => {
                *inst = Inst::new(Op::LoadLocal, inst.imm as u8, 0);
            }
            Op::StoreSlots if inst.aux == 1 && inst.imm <= u16::from(u8::MAX) => {
                *inst = Inst::new(Op::StoreLocal, inst.imm as u8, 0);
            }
            Op::PopSlots if inst.aux == 1 => {
                *inst = Inst::op(Op::Pop);
            }
            Op::DupSlots if inst.aux == 1 => {
                *inst = Inst::op(Op::Dup);
            }
            _ => {}
        }
    }
}

/// Mark `CaseTarget` words following `Switch` and `QueryWith`/`QueryWithout`
/// descriptor words following `QueryOpen` so they are never modified in place
/// or removed during compaction.
fn mark_protected(code: &[Inst], protected: &mut [bool]) {
    let mut i = 0;
    while i < code.len() {
        match code[i].op {
            Op::Switch => {
                let table_len = usize::from(code[i].imm) + 1;
                let end = (i + 1 + table_len).min(code.len());
                for slot in &mut protected[i + 1..end] {
                    *slot = true;
                }
                i = end;
            }
            Op::QueryOpen => {
                let mut j = i + 1;
                while j < code.len() && matches!(code[j].op, Op::QueryWith | Op::QueryWithout) {
                    protected[j] = true;
                    j += 1;
                }
                i = j;
            }
            _ => i += 1,
        }
    }
}

fn collect_targets(code: &[Inst]) -> Vec<bool> {
    let mut is_target = vec![false; code.len()];
    for inst in code {
        if matches!(
            inst.op,
            Op::Jump | Op::JumpIfFalse | Op::JumpIfTrue | Op::CaseTarget
        ) {
            let t = usize::from(inst.imm);
            if t < is_target.len() {
                is_target[t] = true;
            }
        }
    }
    is_target
}

fn resolve_jump_target(code: &[Inst], protected: &[bool], mut target: usize) -> usize {
    for _ in 0..16 {
        if target >= code.len() {
            break;
        }
        if !protected[target] && code[target].op == Op::Nop {
            if target + 1 < code.len() {
                target += 1;
                continue;
            }
            break;
        }
        if !protected[target] && code[target].op == Op::Jump {
            let next = usize::from(code[target].imm);
            if next == target || next >= code.len() {
                break;
            }
            target = next;
            continue;
        }
        break;
    }
    target
}

fn thread_jumps(code: &mut [Inst], protected: &[bool]) -> bool {
    let mut changed = false;
    for i in 0..code.len() {
        if matches!(
            code[i].op,
            Op::Jump | Op::JumpIfFalse | Op::JumpIfTrue | Op::CaseTarget
        ) {
            let old = usize::from(code[i].imm);
            let new = resolve_jump_target(code, protected, old);
            if new != old
                && let Ok(imm) = u16::try_from(new)
            {
                code[i].imm = imm;
                changed = true;
            }
        }
    }
    changed
}

fn eliminate_unreachable(code: &mut [Inst], protected: &mut [bool]) -> bool {
    if code.is_empty() {
        return false;
    }
    let mut reachable = vec![false; code.len()];
    let mut worklist = Vec::with_capacity(16);
    reachable[0] = true;
    worklist.push(0usize);

    while let Some(pc) = worklist.pop() {
        let inst = code[pc];
        match inst.op {
            Op::Ret | Op::Return | Op::ReturnVal | Op::Trap => {}
            Op::Jump => {
                let t = usize::from(inst.imm);
                if t < code.len() && !reachable[t] {
                    reachable[t] = true;
                    worklist.push(t);
                }
            }
            Op::JumpIfFalse | Op::JumpIfTrue => {
                let t = usize::from(inst.imm);
                if t < code.len() && !reachable[t] {
                    reachable[t] = true;
                    worklist.push(t);
                }
                if pc + 1 < code.len() && !reachable[pc + 1] {
                    reachable[pc + 1] = true;
                    worklist.push(pc + 1);
                }
            }
            Op::Switch => {
                let table_len = usize::from(inst.imm) + 1;
                let end = (pc + 1 + table_len).min(code.len());
                for entry in (pc + 1)..end {
                    reachable[entry] = true;
                    let t = usize::from(code[entry].imm);
                    if t < code.len() && !reachable[t] {
                        reachable[t] = true;
                        worklist.push(t);
                    }
                }
            }
            Op::QueryOpen => {
                let mut j = pc + 1;
                while j < code.len() && matches!(code[j].op, Op::QueryWith | Op::QueryWithout) {
                    reachable[j] = true;
                    j += 1;
                }
                if j < code.len() && !reachable[j] {
                    reachable[j] = true;
                    worklist.push(j);
                }
            }
            _ => {
                if pc + 1 < code.len() && !reachable[pc + 1] {
                    reachable[pc + 1] = true;
                    worklist.push(pc + 1);
                }
            }
        }
    }

    let mut changed = false;
    for i in 0..code.len() {
        if !reachable[i] && (protected[i] || code[i].op != Op::Nop) {
            code[i] = Inst::op(Op::Nop);
            protected[i] = false;
            changed = true;
        }
    }
    changed
}

fn next_live_pc(code: &[Inst], protected: &[bool], start: usize) -> Option<usize> {
    let mut j = start;
    while j < code.len() {
        if protected[j] || code[j].op != Op::Nop {
            return Some(j);
        }
        j += 1;
    }
    None
}

fn eliminate_fallthrough_jumps(code: &mut [Inst], protected: &[bool]) -> bool {
    let mut changed = false;
    for i in 0..code.len() {
        if protected[i] || code[i].op != Op::Jump {
            continue;
        }
        if next_live_pc(code, protected, i + 1) == Some(usize::from(code[i].imm)) {
            code[i] = Inst::op(Op::Nop);
            changed = true;
        }
    }
    changed
}

fn is_pure_single_push(inst: Inst) -> bool {
    matches!(
        inst.op,
        Op::PushUnit
            | Op::PushTrue
            | Op::PushFalse
            | Op::PushSmallI32
            | Op::PushConst
            | Op::PushFn
            | Op::PushNone
            | Op::LoadLocal
            | Op::Dup
            | Op::LocalRef
            | Op::ConstRef
    ) || (inst.op == Op::LoadSlots && inst.aux == 1)
}

fn fold_pairs(code: &mut [Inst], protected: &[bool], is_target: &[bool]) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < code.len() {
        if protected[i] || code[i].op == Op::Nop {
            i += 1;
            continue;
        }
        let Some(j) = next_live_pc(code, protected, i + 1) else {
            break;
        };
        if protected[j] || is_target[j] {
            i += 1;
            continue;
        }
        // Any jump target landing on a Nop between i and j would reach j without executing i.
        if ((i + 1)..j).any(|k| is_target[k]) {
            i += 1;
            continue;
        }

        let a = code[i];
        let b = code[j];
        match (a.op, b.op) {
            // Not + JumpIfFalse(t) -> JumpIfTrue(t), and vice versa.
            (Op::Not, Op::JumpIfFalse) => {
                code[i] = Inst::op(Op::Nop);
                code[j] = Inst::new(Op::JumpIfTrue, 0, b.imm);
                changed = true;
            }
            (Op::Not, Op::JumpIfTrue) => {
                code[i] = Inst::op(Op::Nop);
                code[j] = Inst::new(Op::JumpIfFalse, 0, b.imm);
                changed = true;
            }
            // Not + Not -> Nop
            (Op::Not, Op::Not) => {
                code[i] = Inst::op(Op::Nop);
                code[j] = Inst::op(Op::Nop);
                changed = true;
            }
            // Constant branch folding.
            (Op::PushTrue, Op::JumpIfFalse) | (Op::PushFalse, Op::JumpIfTrue) => {
                code[i] = Inst::op(Op::Nop);
                code[j] = Inst::op(Op::Nop);
                changed = true;
            }
            (Op::PushTrue, Op::JumpIfTrue) | (Op::PushFalse, Op::JumpIfFalse) => {
                code[i] = Inst::op(Op::Nop);
                code[j] = Inst::new(Op::Jump, 0, b.imm);
                changed = true;
            }
            // Pure 1-slot push immediately discarded by Pop.
            (_, Op::Pop) if is_pure_single_push(a) => {
                code[i] = Inst::op(Op::Nop);
                code[j] = Inst::op(Op::Nop);
                changed = true;
            }
            _ => {}
        }
        i += 1;
    }
    changed
}

fn single_local_load(inst: Inst) -> Option<u16> {
    match inst.op {
        Op::LoadLocal => Some(u16::from(inst.aux)),
        Op::LoadSlots if inst.aux == 1 => Some(inst.imm),
        _ => None,
    }
}

fn single_local_store(inst: Inst) -> Option<u16> {
    match inst.op {
        Op::StoreLocal => Some(u16::from(inst.aux)),
        Op::StoreSlots if inst.aux == 1 => Some(inst.imm),
        _ => None,
    }
}

fn optimize_locals(
    code: &mut [Inst],
    local_slots: u16,
    param_slots: u16,
    slot_ranges: &[(u16, u16)],
    protected: &[bool],
    is_target: &[bool],
) -> bool {
    let n = usize::from(local_slots);
    if n == 0 {
        return false;
    }

    let mut reads = vec![0u32; n];
    let mut writes = vec![0u32; n];
    let mut pinned = vec![false; n];

    // Parameters are initialized by the caller.
    for slot in pinned.iter_mut().take(usize::from(param_slots).min(n)) {
        *slot = true;
    }

    for (idx, inst) in code.iter().enumerate() {
        if protected[idx] || inst.op == Op::Nop {
            continue;
        }
        match inst.op {
            Op::LoadLocal => {
                let s = usize::from(inst.aux);
                if s < n {
                    reads[s] = reads[s].saturating_add(1);
                }
            }
            Op::StoreLocal => {
                let s = usize::from(inst.aux);
                if s < n {
                    writes[s] = writes[s].saturating_add(1);
                }
            }
            Op::LoadSlots => {
                let start = usize::from(inst.imm);
                let count = usize::from(inst.aux);
                if count == 1 {
                    if start < n {
                        reads[start] = reads[start].saturating_add(1);
                    }
                } else {
                    let end = (start + count).min(n);
                    for s in start..end {
                        reads[s] = reads[s].saturating_add(1);
                        pinned[s] = true;
                    }
                }
            }
            Op::StoreSlots => {
                let start = usize::from(inst.imm);
                let count = usize::from(inst.aux);
                if count == 1 {
                    if start < n {
                        writes[start] = writes[start].saturating_add(1);
                    }
                } else {
                    let end = (start + count).min(n);
                    for s in start..end {
                        writes[s] = writes[s].saturating_add(1);
                        pinned[s] = true;
                    }
                }
            }
            Op::LocalRef => {
                let o = inst.imm;
                if let Some(&(start, len)) = slot_ranges
                    .iter()
                    .find(|&&(start, len)| o >= start && o < start.saturating_add(len))
                {
                    let s0 = usize::from(start);
                    let s1 = (s0 + usize::from(len)).min(n);
                    for p in &mut pinned[s0..s1] {
                        *p = true;
                    }
                } else {
                    let s0 = usize::from(o).min(n);
                    for p in &mut pinned[s0..n] {
                        *p = true;
                    }
                }
            }
            Op::ModelLoadField
            | Op::ModelLoadFieldUntracked
            | Op::ModelStoreField
            | Op::ModelCommit
            | Op::ModelRef => {
                if inst.aux & 0x80 != 0 {
                    let s = usize::from(inst.aux & 0x7f);
                    if s < n {
                        pinned[s] = true;
                    }
                }
            }
            Op::MountBlueprint if inst.aux > 0 => {
                let end = (usize::from(inst.aux) + 1).min(n);
                for p in &mut pinned[..end] {
                    *p = true;
                }
            }
            _ => {}
        }
    }

    let mut changed = false;

    // Eliminate StoreLocal(x) + LoadLocal(x) for single-use non-aliased temps.
    let mut i = 0;
    while i < code.len() {
        if protected[i] || code[i].op == Op::Nop {
            i += 1;
            continue;
        }
        if let Some(slot) = single_local_store(code[i]) {
            let s = usize::from(slot);
            if s < n && !pinned[s] {
                if reads[s] == 0 {
                    // Unread non-aliased store -> Pop (which fold_pairs may erase).
                    code[i] = Inst::op(Op::Pop);
                    changed = true;
                    i += 1;
                    continue;
                }
                if reads[s] == 1
                    && writes[s] == 1
                    && let Some(j) = next_live_pc(code, protected, i + 1)
                    && !protected[j]
                    && !is_target[j]
                    && !((i + 1)..j).any(|k| is_target[k])
                    && single_local_load(code[j]) == Some(slot)
                {
                    code[i] = Inst::op(Op::Nop);
                    code[j] = Inst::op(Op::Nop);
                    changed = true;
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }

    changed
}

fn compact_nops(code: &mut Vec<Inst>, protected: &[bool]) {
    // Only compact if there is at least one removable Nop.
    let has_removable_nop = code
        .iter()
        .enumerate()
        .any(|(i, inst)| !protected[i] && inst.op == Op::Nop);
    if !has_removable_nop {
        return;
    }

    // Keep trailing Nops only if a jump actually targets past the last surviving instruction.
    let is_target = collect_targets(code);
    let last_live = code
        .iter()
        .enumerate()
        .rposition(|(i, inst)| protected[i] || inst.op != Op::Nop);
    let mut keep = vec![true; code.len()];
    for i in 0..code.len() {
        if !protected[i] && code[i].op == Op::Nop {
            let after_last_live = last_live.is_none_or(|last| i > last);
            if !after_last_live || !is_target[i] {
                keep[i] = false;
            }
        }
    }
    // If any kept target jumps to an index after the last kept instruction, keep the last Nop.
    let last_kept = keep.iter().rposition(|&k| k);
    if let Some(lk) = last_kept {
        for (i, &t) in is_target.iter().enumerate() {
            if t && i > lk {
                keep[i] = true;
            }
        }
    } else if !code.is_empty() {
        // Never produce an empty function body from a non-empty one.
        keep[code.len() - 1] = true;
    }

    let mut remap = vec![0u16; code.len()];
    let mut new_code = Vec::with_capacity(code.len());
    for (i, &inst) in code.iter().enumerate() {
        remap[i] = new_code.len() as u16;
        if keep[i] {
            new_code.push(inst);
        }
    }
    // If a removed index fell right after the last kept instruction, clamp safely
    // (unreachable unless dead code pointed past end).
    let max_idx = new_code.len().saturating_sub(1) as u16;
    for slot in &mut remap {
        if usize::from(*slot) >= new_code.len() {
            *slot = max_idx;
        }
    }

    for inst in &mut new_code {
        if matches!(
            inst.op,
            Op::Jump | Op::JumpIfFalse | Op::JumpIfTrue | Op::CaseTarget
        ) {
            let old = usize::from(inst.imm);
            if old < remap.len() {
                inst.imm = remap[old];
            }
        }
    }

    *code = new_code;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_jumps_and_removes_fallthrough() {
        let mut code = vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::JumpIfFalse, 0, 3),
            Inst::new(Op::Jump, 0, 4),
            Inst::new(Op::Jump, 0, 5),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::op(Op::Ret),
        ];
        optimize(&mut code, 1, 1, &[(0, 1)]);
        assert_eq!(
            code,
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::JumpIfFalse, 0, 3),
                Inst::new(Op::PushSmallI32, 0, 1),
                Inst::op(Op::Ret),
            ]
        );
    }

    #[test]
    fn folds_not_branch_and_dead_temp() {
        let mut code = vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::op(Op::Not),
            Inst::new(Op::JumpIfFalse, 0, 7),
            Inst::op(Op::PushUnit),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ];
        optimize(&mut code, 2, 1, &[(0, 1), (1, 1)]);
        assert_eq!(
            code,
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::JumpIfTrue, 0, 2),
                Inst::op(Op::Ret),
            ]
        );
    }

    #[test]
    fn preserves_switch_table_and_remaps_targets() {
        let mut code = vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::op(Op::PushUnit),
            Inst::new(Op::PopSlots, 1, 0),
            Inst::new(Op::Switch, 0, 1),
            Inst::new(Op::CaseTarget, 0, 6),
            Inst::new(Op::CaseTarget, 0, 8),
            Inst::new(Op::PushSmallI32, 0, 10),
            Inst::op(Op::Ret),
            Inst::new(Op::PushSmallI32, 0, 20),
            Inst::op(Op::Ret),
        ];
        optimize(&mut code, 1, 1, &[(0, 1)]);
        assert_eq!(
            code,
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::Switch, 0, 1),
                Inst::new(Op::CaseTarget, 0, 4),
                Inst::new(Op::CaseTarget, 0, 6),
                Inst::new(Op::PushSmallI32, 0, 10),
                Inst::op(Op::Ret),
                Inst::new(Op::PushSmallI32, 0, 20),
                Inst::op(Op::Ret),
            ]
        );
    }

    #[test]
    fn preserves_query_filters_and_local_ref_alias() {
        let mut code = vec![
            Inst::new(Op::QueryOpen, 0, 1),
            Inst::new(Op::QueryWith, 0, 2),
            Inst::new(Op::LocalRef, 0, 1),
            Inst::op(Op::Pop),
            Inst::new(Op::PushSmallI32, 0, 7),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::op(Op::Ret),
        ];
        // Note: LocalRef(1)+Pop is erased ONLY if LocalRef wasn't live; here test pinned alias:
        let mut aliased = vec![
            Inst::new(Op::QueryOpen, 0, 1),
            Inst::new(Op::QueryWith, 0, 2),
            Inst::new(Op::PushSmallI32, 0, 7),
            Inst::new(Op::StoreLocal, 2, 0),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::LocalRef, 0, 1),
            Inst::new(Op::RefLoad, 1, 1),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ];
        // Slots 1..3 belong to one aggregate; LocalRef(1) must pin slot 2 as well.
        optimize(&mut aliased, 3, 1, &[(0, 1), (1, 2)]);
        assert_eq!(aliased[0], Inst::new(Op::QueryOpen, 0, 1));
        assert_eq!(aliased[1], Inst::new(Op::QueryWith, 0, 2));
        assert!(
            aliased.contains(&Inst::new(Op::StoreLocal, 2, 0)),
            "aliased local store must not be eliminated: {aliased:?}"
        );
        // Meanwhile dead LocalRef+Pop in `code` can be folded safely.
        optimize(&mut code, 2, 1, &[(0, 1), (1, 1)]);
        assert_eq!(code[0], Inst::new(Op::QueryOpen, 0, 1));
        assert_eq!(code[1], Inst::new(Op::QueryWith, 0, 2));
    }
}
