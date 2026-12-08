//! The init function a module model gets from its `new()`: it calls `new`
//! and stores each returned field into the new instance, which it
//! addresses by the model's selector.

use mircc::codegen::ops::Op;
use mircc::codegen::{ModelSlots, Models};
use mircc::new_pipeline::{self, Input};

const SOURCE: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::TextDocument;

#[model]
pub struct Profile {
    pub name: String,
    pub score: Option<i32>,
    pub big: i64,
    pub input: model!(owned TextDocument),
}

#[model]
impl Profile {
    pub fn new() -> Self {
        let mut d = TextDocument::new();
        d.set_text("Draft").unwrap();
        Self {
            name: String::from("Alice"),
            score: Some(3),
            big: 1 << 40,
            input: d.into(),
        }
    }
}
"#;

#[test]
fn init_stores_what_new_returns() {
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
        "Profile".into(),
        ModelSlots {
            selector: 2,
            fields: vec![Some(0), Some(1), Some(2), Some(4)],
            ..Default::default()
        },
    );
    let module = new_pipeline::codegen_with_models(&program, &apis, &models).expect("codegen");
    let init = usize::from(module.model_inits["Profile"]);
    let f = &module.functions[init];
    assert_eq!(f.name, "Profile#init");
    assert_eq!((f.param_slots, f.ret_slots), (0, 0));
    let new = module
        .functions
        .iter()
        .position(|f| f.name == "Profile::new")
        .expect("new is emitted");
    assert_eq!((f.code[0].op, f.code[0].imm), (Op::CallN, new as u16));
    // `name`, `score` (boxed), `big` as `big` and `big#1`, `input`.
    let stores: Vec<(u8, u16)> = f
        .code
        .iter()
        .filter(|i| i.op == Op::ModelStoreField)
        .map(|i| (i.aux, i.imm))
        .collect();
    assert_eq!(stores, [(2, 0), (2, 1), (2, 3), (2, 2), (2, 4)]);
    assert!(f.code.iter().all(|i| i.op != Op::ModelCommit));
}
