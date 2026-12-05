//! The role-only pipeline: a mutating method runs as an update of its
//! instance's native root. A method called from a method of the same
//! instance belongs to the caller's update; a trap rejects the update, and
//! where the root takes no update the call traps before writing.

mod support;

use mirui::app::App;
use mirvm::error::{TrapCode, VmError};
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

        pub fn add_or_trap(&mut self, divisor: i32) {
            self.n += 100;
            // A zero divisor traps after the first write.
            self.n += 10 / divisor - 10;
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
    try_call(app, id, method, args).unwrap();
}

fn try_call(app: &mut Headless, id: ModuleId, method: &str, args: &[Val]) -> Result<Val, VmError> {
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    VmRuntime::call_model_method(&mut app.world, id, slot, method, args)
}

fn trap_code(error: VmError) -> TrapCode {
    match error {
        VmError::Trap(info) => info.code,
        other => panic!("expected a trap, got {other:?}"),
    }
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

#[test]
fn a_trap_rejects_the_update_and_keeps_its_writes() {
    let module = compile(SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&module).expect("load").id();

    assert!(try_call(&mut app, id, "add_or_trap", &[Val::i32(0)]).is_err());
    assert_eq!(
        n(&app, id),
        (Val::i32(100), 0),
        "the write stays, unpublished"
    );
    call(&mut app, id, "add", &[]);
    assert_eq!(
        n(&app, id),
        (Val::i32(101), 1),
        "the next update publishes once"
    );
}

#[test]
fn a_read_only_callback_traps_before_writing() {
    let module = compile(SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&module).expect("load").id();

    let error = mirui::core::model::with_model_read_only(|| {
        try_call(&mut app, id, "add_or_trap", &[Val::i32(1)])
    })
    .unwrap_err();
    assert_eq!(trap_code(error), TrapCode::ModelNotWritable);
    assert_eq!(n(&app, id), (Val::i32(0), 0), "nothing was written");
    call(&mut app, id, "add_or_trap", &[Val::i32(1)]);
    assert_eq!(n(&app, id), (Val::i32(100), 1), "the instance is healthy");
}
