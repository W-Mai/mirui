//! `#[model(change = C, watch(..))]` in typed code: the predicate the VM
//! runs on a returned change, and `{name}_revision()` reading the revision
//! the role lowering keeps after the declared fields.

use mircc::codegen::ops::Op;
use mircc::codegen::{CodegenModule, ModelSlots, Models};
use mircc::new_pipeline::{self, Input};

const SOURCE: &str = r#"
use mirui::prelude::*;

#[derive(Clone, Copy)]
pub struct Change(u8);

impl Change {
    pub const NONE: Self = Self(0);
    pub const VISUAL: Self = Self(1);
    pub const SAVE: Self = Self(2);

    pub fn contains(self, mask: Self) -> bool {
        self.0 & mask.0 == mask.0
    }
}

#[model(change = Change, watch(visual = Change::VISUAL, save = Change::SAVE))]
pub struct Meter {
    #[observe]
    pub n: i32,
}

#[model]
impl Meter {
    pub fn new() -> Self {
        Self { n: 0 }
    }

    pub fn bump(&mut self) -> Change {
        self.n += 1;
        if self.n > 3 { Change::SAVE } else { Change::NONE }
    }

    pub fn saved(&self) -> u64 {
        self.save_revision()
    }
}
"#;

/// `Meter` at selector 1: `n`, then the `visual` and `save` revisions as
/// two schema fields each.
fn module() -> CodegenModule {
    let empty = std::collections::BTreeMap::new();
    let input = Input::Virtual {
        root: SOURCE,
        submodules: &empty,
    };
    let apis = new_pipeline::catalog_apis(&[]);
    let program = new_pipeline::program(&input, &apis).expect("front end");
    let mut models = Models {
        init_fns: true,
        ..Default::default()
    };
    models.models.insert(
        "Meter".into(),
        ModelSlots {
            selector: 1,
            fields: vec![Some(0), Some(1), Some(3)],
            ..Default::default()
        },
    );
    new_pipeline::codegen_with_models(&program, &apis, &models).expect("codegen")
}

#[test]
fn predicate_takes_the_change_and_returns_a_bit_set() {
    let module = module();
    let f = module
        .functions
        .iter()
        .find(|f| f.name == "Meter::__mirui_watch")
        .expect("predicate is emitted");
    assert_eq!((f.param_slots, f.ret_slots), (1, 1));
    // One `contains` call per watch.
    let contains = module
        .functions
        .iter()
        .position(|f| f.name == "Change::contains")
        .expect("contains is emitted");
    let calls = f
        .code
        .iter()
        .filter(|i| i.imm == contains as u16 && matches!(i.op, Op::Call | Op::CallN))
        .count();
    assert_eq!(calls, 2);
}

#[test]
fn revision_reads_two_tracked_slots_after_the_fields() {
    let module = module();
    let f = module
        .functions
        .iter()
        .find(|f| f.name == "Meter::saved")
        .expect("saved is emitted");
    let loads: Vec<(Op, u8, u16)> = f
        .code
        .iter()
        .filter(|i| matches!(i.op, Op::ModelLoadField | Op::ModelLoadFieldUntracked))
        .map(|i| (i.op, i.aux, i.imm))
        .collect();
    assert_eq!(
        loads,
        [(Op::ModelLoadField, 1, 3), (Op::ModelLoadField, 1, 4)]
    );
    assert_eq!(f.ret_slots, 2);
}

#[test]
fn init_stores_only_the_declared_fields() {
    let module = module();
    let f = &module.functions[usize::from(module.model_inits["Meter"])];
    let stores: Vec<(u8, u16)> = f
        .code
        .iter()
        .filter(|i| i.op == Op::ModelStoreField)
        .map(|i| (i.aux, i.imm))
        .collect();
    assert_eq!(stores, [(1, 0)]);
}
