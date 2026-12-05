//! The role-only pipeline: a method called from a method of the same Model
//! instance belongs to the caller's transaction.

mod support;

use mirui::app::App;
use mirvm::runtime::{MirvmAppExt, ModuleId, VmRuntime};
use mirvm::val::Val;
use support::Headless;
use support::conformance::compile;

const SOURCE: &str = r#"
    #[model]
    pub struct Ledger {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Ledger {
        pub fn new() -> Self {
            Self { n: 0 }
        }

        pub fn add(&mut self) {
            self.n += 1;
        }

        pub fn add_then(&mut self, ok: bool) -> Result<(), u8> {
            self.add();
            self.n += 10;
            if ok { Ok(()) } else { Err(1) }
        }
    }
"#;

/// `n` and how often its readers were notified.
fn n(app: &Headless, id: ModuleId) -> (Val, u32) {
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slot = rt
        .get_model_slot(rt.module_model_slots(id).unwrap()[0])
        .unwrap();
    let field = &slot.fields[usize::from(slot.field_index("n").unwrap())];
    (field.value, field.signal.get_untracked())
}

fn call(app: &mut Headless, id: ModuleId, method: &str, args: &[Val]) {
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    VmRuntime::call_model_method(&mut app.world, id, slot, method, args).unwrap();
}

#[test]
fn inner_writes_publish_with_the_outer_transaction() {
    let module = compile(SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&module).expect("load").id();

    call(&mut app, id, "add_then", &[Val::bool(false)]);
    assert_eq!(
        n(&app, id),
        (Val::i32(11), 0),
        "an Err publishes the inner write neither"
    );
    call(&mut app, id, "add_then", &[Val::bool(true)]);
    assert_eq!(n(&app, id), (Val::i32(22), 1), "one publish");
    call(&mut app, id, "add", &[]);
    assert_eq!(
        n(&app, id),
        (Val::i32(23), 2),
        "called alone, it is the transaction"
    );
}
