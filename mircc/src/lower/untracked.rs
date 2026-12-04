//! Values written without `$` in `ui!` are read once, like the native build
//! reads them when the tree is built. The VM evaluates them inside a binding
//! effect, so their functions are compiled with every reactive read untracked:
//! model fields and signals are read without subscribing, and module functions
//! they call run as untracked copies. The effect then has no dependency and
//! never runs again.

use std::collections::BTreeMap;

use mirvm::format::{FunctionFlags, FunctionSlots, Inst, Op};

use super::Lowerer;

/// A compiled function, kept so an untracked copy can be made of it.
#[derive(Clone)]
pub(super) struct FunctionRecord {
    pub(super) name: String,
    pub(super) flags: FunctionFlags,
    pub(super) arity: u8,
    pub(super) locals: u8,
    pub(super) max_stack: u8,
    /// Slot-model function (`CallN` calling convention) when set.
    pub(super) slots: Option<FunctionSlots>,
    pub(super) code: Vec<Inst>,
}

#[derive(Default)]
pub(super) struct Untracked {
    /// Functions added while set are compiled untracked.
    pub(super) active: bool,
    functions: BTreeMap<u16, FunctionRecord>,
    /// Untracked copy of each function, `None` while the copy is being made.
    copies: BTreeMap<u16, Option<u16>>,
}

impl Lowerer {
    /// Run `f` with functions compiled untracked when `once` is set.
    pub(super) fn reading_once<R>(&mut self, once: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.untracked.active;
        self.untracked.active = once || saved;
        let result = f(self);
        self.untracked.active = saved;
        result
    }

    pub(super) fn record_function(&mut self, index: u16, record: FunctionRecord) {
        self.untracked.functions.insert(index, record);
    }

    /// `code` with every reactive read untracked.
    pub(super) fn untrack_code(&mut self, mut code: Vec<Inst>) -> Vec<Inst> {
        for inst in &mut code {
            match inst.op {
                Op::ModelLoadField => inst.op = Op::ModelLoadFieldUntracked,
                Op::SignalGet => inst.aux = 1,
                Op::Call | Op::CallN => inst.imm = self.untracked_copy(inst.imm),
                _ => {}
            }
        }
        code
    }

    fn untracked_copy(&mut self, index: u16) -> u16 {
        match self.untracked.copies.get(&index) {
            Some(Some(copy)) => return *copy,
            // Recursion: the copy in progress calls the tracked original.
            Some(None) => return index,
            None => {}
        }
        let Some(record) = self.untracked.functions.get(&index).cloned() else {
            return index;
        };
        self.untracked.copies.insert(index, None);
        let code = self.untrack_code(record.code);
        let copy = self.add_function_as_is(FunctionRecord {
            name: format!("{}#once", record.name),
            code,
            ..record
        });
        self.untracked.copies.insert(index, Some(copy));
        copy
    }
}
