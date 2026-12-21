use super::*;

#[test]
fn drops_only_in_range_discarded_compose_arguments() {
    let mut code = vec![
        Inst::new(Op::LoadComposeArg, 7, 0),
        Inst::op(Op::Pop),
        Inst::new(Op::LoadComposeArg, 8, 0),
        Inst::op(Op::Pop),
        Inst::new(Op::LoadComposeArg, 1, 0),
        Inst::op(Op::Ret),
    ];
    let expected = code[2..].to_vec();
    optimize(&mut code, 0, 0, &[]);
    assert_eq!(code, expected);
}

#[test]
fn joins_adjacent_slot_reads_and_remaps_branch_destinations() {
    let mut code = vec![
        Inst::new(Op::LoadLocal, 0, 0),
        Inst::new(Op::JumpIfFalse, 0, 6),
        Inst::new(Op::LoadLocal, 1, 0),
        Inst::new(Op::LoadSlots, 2, 2),
        Inst::new(Op::LoadLocal, 4, 0),
        Inst::op(Op::Ret),
        Inst::new(Op::LoadSlots, 4, 0),
        Inst::op(Op::Ret),
    ];
    optimize(&mut code, 5, 5, &[]);
    assert_eq!(
        code,
        [
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::JumpIfFalse, 0, 4),
            Inst::new(Op::LoadSlots, 4, 1),
            Inst::op(Op::Ret),
            Inst::new(Op::LoadSlots, 4, 0),
            Inst::op(Op::Ret),
        ]
    );
}

#[test]
fn preserves_arithmetic_fusion_and_noncontiguous_reads() {
    use crate::codegen::ops::{ArithOp, NumKind, arith};
    let mut code = vec![
        Inst::new(Op::LoadLocal, 0, 0),
        Inst::new(Op::LoadLocal, 1, 0),
        arith(ArithOp::Sub, NumKind::I32),
        Inst::new(Op::StoreLocal, 2, 0),
        Inst::new(Op::LoadLocal, 3, 0),
        Inst::new(Op::LoadLocal, 2, 0),
        Inst::op(Op::Ret),
    ];
    let before = code.clone();
    optimize(&mut code, 4, 4, &[]);
    assert_eq!(code, before);
}

#[test]
fn never_joins_across_a_switch_target_or_overflows_the_count() {
    let mut code = vec![
        Inst::new(Op::Switch, 0, 1),
        Inst::new(Op::CaseTarget, 0, 3),
        Inst::new(Op::CaseTarget, 0, 5),
        Inst::new(Op::LoadSlots, 254, 0),
        Inst::new(Op::LoadLocal, 254, 0),
        Inst::new(Op::LoadLocal, 255, 0),
        Inst::new(Op::LoadSlots, 255, 256),
        Inst::new(Op::LoadSlots, 1, 511),
        Inst::op(Op::Ret),
    ];
    optimize(&mut code, 512, 512, &[]);
    assert_eq!(code[2], Inst::new(Op::CaseTarget, 0, 4));
    assert_eq!(code[3], Inst::new(Op::LoadSlots, 255, 0));
    assert_eq!(code[4], Inst::new(Op::LoadLocal, 255, 0));
    assert_eq!(code[5], Inst::new(Op::LoadSlots, 255, 256));
    assert_eq!(code[6], Inst::new(Op::LoadSlots, 1, 511));
}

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
    // Note: LocalRef(1) passed to CallN escapes, so slots 1..3 stay pinned.
    let mut aliased = vec![
        Inst::new(Op::QueryOpen, 0, 1),
        Inst::new(Op::QueryWith, 0, 2),
        Inst::new(Op::PushSmallI32, 0, 7),
        Inst::new(Op::StoreLocal, 2, 0),
        Inst::new(Op::LoadLocal, 2, 0),
        Inst::new(Op::LocalRef, 0, 1),
        Inst::new(Op::CallN, 0, 0),
        Inst::op(Op::Ret),
    ];
    // Slots 1..3 belong to one aggregate; escaping LocalRef(1) must pin slot 2 as well.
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

#[test]
fn folds_local_ref_load_and_propagates_copies() {
    let mut code = vec![
        Inst::new(Op::LoadLocal, 0, 0),
        Inst::new(Op::StoreLocal, 1, 0),
        Inst::new(Op::LocalRef, 0, 1),
        Inst::new(Op::StoreLocal, 2, 0),
        Inst::new(Op::LoadLocal, 2, 0),
        Inst::new(Op::RefLoad, 1, 0),
        Inst::new(Op::StoreLocal, 3, 0),
        Inst::new(Op::LoadLocal, 3, 0),
        Inst::op(Op::Ret),
    ];
    optimize(&mut code, 4, 1, &[(0, 1), (1, 1), (2, 1), (3, 1)]);
    assert_eq!(
        code,
        vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::Ret)]
    );
}
