use super::*;
use crate::Access;
use alloc::vec::Vec;

fn ops(access: Access) -> Vec<Op> {
    (0..=u8::MAX)
        .filter_map(Op::from_u8)
        .filter(|&op| op_access(Inst::new(op, 0, 0)) == access)
        .collect()
}

/// The opcodes that need more than reads, whatever their operands. A
/// new opcode is classified in `op_access` before it compiles; these
/// lists pin which class each one is in.
#[test]
fn every_opcode_is_classified() {
    assert_eq!(ops(Access::Model), [Op::ModelStoreField, Op::ModelCommit]);
    assert_eq!(
        ops(Access::Stage),
        [
            Op::CmdInsertLocalComp,
            Op::CmdRemoveComp,
            Op::CmdDespawn,
            Op::CmdEmit,
        ]
    );
    assert_eq!(
        ops(Access::World),
        [
            Op::MountBlueprint,
            Op::LocalCompStoreField,
            Op::SetupAddSystem,
            Op::SetupAddTimer,
            Op::SetupInstallStyleSheet,
        ]
    );
}
