//! The role-only pipeline: a mutating method runs as an update of its
//! instance's native root. A method called from a method of the same
//! instance belongs to the caller's update; a trap rejects the update, and
//! where the root takes no update the call traps before writing. An owned
//! instance's update is one of its owner's root.

use crate::support;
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
    (
        field.value,
        field
            .signal
            .as_ref()
            .expect("observed field signal")
            .get_untracked(),
    )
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

const OWNED: &str = r#"
    #[model]
    pub struct Tally {
        #[observe]
        pub c: i32,
    }

    #[model]
    impl Tally {
        pub fn new() -> Self {
            Self { c: 0 }
        }

        pub fn bump(&mut self) {
            self.c += 1;
        }
    }

    #[model]
    pub struct Book {
        #[observe]
        pub n: i32,
        pub tally: model!(owned Tally),
    }

    #[model]
    impl Book {
        pub fn new() -> Self {
            Self { n: 0, tally: Tally::new().into() }
        }

        pub fn bump_then(&mut self, ok: bool) -> Result<(), u8> {
            self.tally.bump();
            self.n += 1;
            if ok { Ok(()) } else { Err(1) }
        }
    }
"#;

/// The slot of the instance named `name`.
fn slot_named(app: &Headless, id: ModuleId, name: &str) -> mirvm::model::ModelSlotId {
    let rt = app.world.resource::<VmRuntime>().unwrap();
    *rt.module_model_slots(id)
        .unwrap()
        .iter()
        .find(|&&slot| rt.get_model_slot(slot).unwrap().name == name)
        .unwrap()
}

/// Field `field` of instance `name` and how often its readers were notified.
fn field(app: &Headless, id: ModuleId, name: &str, field: &str) -> (Val, u32) {
    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slot = rt.get_model_slot(slot_named(app, id, name)).unwrap();
    let field = &slot.fields[usize::from(slot.field_index(field).unwrap())];
    (
        field.value,
        field
            .signal
            .as_ref()
            .expect("observed field signal")
            .get_untracked(),
    )
}

fn call_on(
    app: &mut Headless,
    id: ModuleId,
    name: &str,
    method: &str,
    args: &[Val],
) -> Result<Val, VmError> {
    let slot = slot_named(app, id, name);
    VmRuntime::call_model_method(&mut app.world, id, slot, method, args)
}

#[test]
fn an_owned_instance_updates_with_its_owner() {
    let module = compile(OWNED).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&module).expect("load").id();

    call_on(&mut app, id, "Book", "bump_then", &[Val::bool(false)]).unwrap();
    assert_eq!(
        field(&app, id, "Tally", "c"),
        (Val::i32(1), 0),
        "the owner's Err rejects the child's write too"
    );
    assert_eq!(field(&app, id, "Book", "n"), (Val::i32(1), 0));
    call_on(&mut app, id, "Book", "bump_then", &[Val::bool(true)]).unwrap();
    assert_eq!(
        field(&app, id, "Tally", "c"),
        (Val::i32(2), 1),
        "one publish"
    );
    assert_eq!(field(&app, id, "Book", "n"), (Val::i32(2), 1));

    call_on(&mut app, id, "Tally", "bump", &[]).unwrap();
    assert_eq!(
        field(&app, id, "Tally", "c"),
        (Val::i32(3), 2),
        "called alone, the child's update is its root's"
    );
    assert_eq!(field(&app, id, "Book", "n"), (Val::i32(2), 1));

    let error =
        mirui::core::model::with_model_read_only(|| call_on(&mut app, id, "Tally", "bump", &[]))
            .unwrap_err();
    assert_eq!(trap_code(error), TrapCode::ModelNotWritable);
    assert_eq!(field(&app, id, "Tally", "c"), (Val::i32(3), 2));
}

/// A reload that gives an instance an owned one registers the trees again:
/// the owner keeps its values, and the new child's update is the owner's.
#[test]
fn a_reload_that_adds_an_owned_instance_registers_its_tree() {
    let alone = OWNED
        .replace("pub tally: model!(owned Tally),", "")
        .replace("Self { n: 0, tally: Tally::new().into() }", "Self { n: 0 }")
        .replace("self.tally.bump();", "");
    let first = compile(&alone).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(16, 16);
    let id = app.load_module(&first).expect("load").id();
    call_on(&mut app, id, "Book", "bump_then", &[Val::bool(true)]).unwrap();
    assert_eq!(field(&app, id, "Book", "n"), (Val::i32(1), 1));

    let owned = compile(OWNED).unwrap_or_else(|error| panic!("{error}"));
    VmRuntime::reload_module(&mut app.world, id, &owned).expect("reload");
    assert_eq!(field(&app, id, "Book", "n").0, Val::i32(1), "kept");
    call_on(&mut app, id, "Book", "bump_then", &[Val::bool(false)]).unwrap();
    assert_eq!(
        field(&app, id, "Tally", "c"),
        (Val::i32(1), 0),
        "rejected with its owner"
    );
    call_on(&mut app, id, "Tally", "bump", &[]).unwrap();
    assert_eq!(field(&app, id, "Tally", "c"), (Val::i32(2), 1));
}
