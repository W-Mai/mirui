#![cfg(feature = "std")]
//! A `&self` method that takes a closure, called on a query row's
//! component: the component is borrowed from the World in place, never
//! copied, and the closure runs with the World shared. It may stage
//! commands, which apply after the run, but cannot change the World
//! directly. A `&mut self` method with a closure changes the row's
//! component in place, and its closure runs with no World at all.

use std::sync::atomic::{AtomicUsize, Ordering};

use mirui::api::{CallableRef, NativeApi};
use mirui::app::App;
use mirvm::format::{CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
use mirvm::native::Trap;
use mirvm::num::{ArithOp, NumKind};
use mirvm::{FnId, ReadOnlyWrite, TrapCode, Val, VmError, VmRuntime};

/// How many times a `Note` was cloned.
static CLONES: AtomicUsize = AtomicUsize::new(0);

mod ext {
    use mirui::__macro_support::DeferredCommands;
    use mirui::ecs::World;
    use mirui::ecs::{CommandCommitError, DeferredOperation};

    /// A note whose methods read it through a callback.
    #[mirui::component]
    #[mirui::native(namespace = "lendrow", opaque, component)]
    pub struct Note {
        pub text: String,
    }

    impl Clone for Note {
        fn clone(&self) -> Self {
            super::CLONES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            Self {
                text: self.text.clone(),
            }
        }
    }

    #[mirui::native(namespace = "lendrow")]
    impl Note {
        /// `f` of the note's length.
        pub fn measure(&self, f: impl FnOnce(i32) -> i32) -> i32 {
            f(self.text.len() as i32)
        }

        /// `f` of the note's length; marks the note with `!`.
        pub fn edit(&mut self, f: impl FnOnce(i32) -> i32) -> i32 {
            let n = f(self.text.len() as i32);
            self.text.push('!');
            n
        }
    }

    /// A count commands add to.
    #[mirui::native(namespace = "lendrow", resource)]
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Tally(pub i32);

    pub trait TallyCommands {
        fn add_tally(&mut self, by: i32);
    }

    struct Add(i32);

    impl DeferredOperation for Add {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            if let Some(tally) = world.resource_mut::<Tally>() {
                tally.0 += self.0;
            }
            Ok(())
        }
    }

    #[mirui::native]
    impl TallyCommands for DeferredCommands<'_> {
        fn add_tally(&mut self, by: i32) {
            self.enqueue(Add(by));
        }
    }

    /// The tally as the World holds it now.
    #[mirui::native]
    pub fn tally(world: &World) -> i32 {
        world.resource::<Tally>().map_or(0, |t| t.0)
    }

    /// Set the tally directly.
    #[mirui::native]
    pub fn set_tally(world: &mut World, to: i32) {
        world.insert_resource(Tally(to));
    }

    mirui::native_manifest! {
        pub LendRow;
        namespace = "lendrow";
        version = 1;
        types: [Note, Tally];
        impls: [Note];
        fns: [tally, set_tally];
        resources: [Tally];
        commands: [TallyCommands_for_DeferredCommands];
        components: [Note];
    }
}

/// The local id of the callable `name` (a `Note` method, a function or a
/// command).
fn callable(name: &str) -> u16 {
    ext::LendRow::description()
        .callables()
        .find_map(|(id, callable)| {
            let found = match callable {
                CallableRef::Method { owner, item } => {
                    item.name == name
                        && matches!(owner.self_ty, mirui::api::TyRef::Named(p) if p.name == "Note")
                }
                CallableRef::Fn { item, .. } => item.name == name,
                CallableRef::Command(item) => item.name == name,
                _ => false,
            };
            found.then_some(id)
        })
        .unwrap_or_else(|| panic!("{name} is described"))
}

/// The module's functions.
struct Fns {
    /// `measure(row, f)`.
    measure: FnId,
    /// `measure(row, f)`, then the tally as the World holds it.
    measure_then_tally: FnId,
    /// `edit(row, f)`.
    edit: FnId,
    /// Closure: doubles its argument.
    double: FnId,
    /// Closure: stages adding its argument to the tally.
    stage: FnId,
    /// Closure: sets the tally directly.
    write: FnId,
    /// Closure: reads the tally.
    read: FnId,
}

fn module() -> (Vec<u8>, Fns) {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let desc = ext::LendRow::description();
    let dep = b.add_native_dependency("lendrow", 1, desc.fingerprint);
    let measure = b.add_native_import(dep, callable("measure"), 3, 1);
    let edit = b.add_native_import(dep, callable("edit"), 3, 2);
    let add = b.add_native_import(dep, callable("add_tally"), 1, 0);
    let tally = b.add_native_import(dep, callable("tally"), 0, 1);
    let set = b.add_native_import(dep, callable("set_tally"), 1, 0);
    let slots = |param_slots, local_slots| FunctionSlots {
        param_slots,
        ret_slots: 1,
        local_slots,
        max_stack: 6,
    };
    let mut add_fn =
        |name, code| FnId(b.add_function_slots(name, FunctionFlags::NONE, slots(2, 2), code));
    // Function arguments: the row and the closure (`fn_ref`, env).
    let call_row = |import| {
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::op(Op::PushUnit),
            Inst::new(Op::NativeCall, 0, import),
        ]
    };
    let fns = Fns {
        measure: add_fn(
            "measure",
            [call_row(measure), vec![Inst::op(Op::Ret)]].concat(),
        ),
        measure_then_tally: add_fn(
            "measure_then_tally",
            [
                call_row(measure),
                vec![
                    Inst::op(Op::Pop),
                    Inst::new(Op::NativeCall, 0, tally),
                    Inst::op(Op::Ret),
                ],
            ]
            .concat(),
        ),
        edit: add_fn("edit", [call_row(edit), vec![Inst::op(Op::Ret)]].concat()),
        // Closures: the environment, then the argument.
        double: add_fn(
            "double",
            vec![
                Inst::new(Op::LoadSlots, 1, 1),
                Inst::new(Op::PushSmallI32, 0, 2),
                Inst::new(Op::Arith, (ArithOp::Mul as u8) << 4 | NumKind::I32 as u8, 0),
                Inst::op(Op::Ret),
            ],
        ),
        stage: add_fn(
            "stage",
            vec![
                Inst::new(Op::LoadSlots, 1, 1),
                Inst::new(Op::NativeCall, 0, add),
                Inst::new(Op::LoadSlots, 1, 1),
                Inst::op(Op::Ret),
            ],
        ),
        write: add_fn(
            "write",
            vec![
                Inst::new(Op::LoadSlots, 1, 1),
                Inst::new(Op::NativeCall, 0, set),
                Inst::new(Op::LoadSlots, 1, 1),
                Inst::op(Op::Ret),
            ],
        ),
        read: add_fn(
            "read",
            vec![Inst::new(Op::NativeCall, 0, tally), Inst::op(Op::Ret)],
        ),
    };
    (b.encode(), fns)
}

type TestApp =
    App<mirui::surface::framebuf::FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;

fn setup() -> (TestApp, mirvm::ModuleId, Fns, mirui::ecs::Entity) {
    let (bytes, fns) = module();
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::LendRow>().unwrap());
    app.world.insert_resource(ext::Tally(0));
    let id = VmRuntime::load_mrvm(&mut app.world, bytes.into()).unwrap();
    let row = app.world.spawn(ext::Note {
        text: "hello".into(),
    });
    (app, id, fns, row)
}

fn run(
    app: &mut TestApp,
    id: mirvm::ModuleId,
    func: FnId,
    row: mirui::ecs::Entity,
    closure: FnId,
) -> Result<Val, VmError> {
    let args = [Val::from_entity(row), Val::fn_ref(closure.0)];
    let mut out = [Val::UNIT; 2];
    let count = VmRuntime::call_slots(&mut app.world, id, func, &args, &mut out)?;
    // A `&mut self` call returns the receiver's slot before the result.
    Ok(out[count - 1])
}

#[test]
fn a_query_row_receiver_is_borrowed_in_place() {
    let (mut app, id, fns, row) = setup();
    CLONES.store(0, Ordering::Relaxed);
    let out = run(&mut app, id, fns.measure, row, fns.double).unwrap();
    assert_eq!(out.as_i32(), Ok(10));
    assert_eq!(CLONES.load(Ordering::Relaxed), 0, "the row is never cloned");
}

#[test]
fn a_closure_under_a_row_borrow_stages_commands_for_after_the_run() {
    let (mut app, id, fns, row) = setup();
    // Read during the run: the command has not applied yet.
    let during = run(&mut app, id, fns.measure_then_tally, row, fns.stage).unwrap();
    assert_eq!(during.as_i32(), Ok(0));
    assert_eq!(app.world.resource::<ext::Tally>(), Some(&ext::Tally(5)));
    let out = run(&mut app, id, fns.measure, row, fns.stage).unwrap();
    assert_eq!(out.as_i32(), Ok(5));
    assert_eq!(app.world.resource::<ext::Tally>(), Some(&ext::Tally(10)));
}

#[test]
fn a_closure_under_a_row_borrow_cannot_write_the_world() {
    let (mut app, id, fns, row) = setup();
    let result = run(&mut app, id, fns.measure, row, fns.write);
    assert!(
        matches!(result, Err(VmError::ReadOnly(ReadOnlyWrite::World))),
        "{result:?}"
    );
    assert_eq!(app.world.resource::<ext::Tally>(), Some(&ext::Tally(0)));
}

#[test]
fn a_mut_self_method_with_a_closure_changes_the_row_in_place() {
    let (mut app, id, fns, row) = setup();
    CLONES.store(0, Ordering::Relaxed);
    let out = run(&mut app, id, fns.edit, row, fns.double).unwrap();
    assert_eq!(out.as_i32(), Ok(10));
    assert_eq!(CLONES.load(Ordering::Relaxed), 0, "the row is never cloned");
    assert_eq!(
        app.world.get::<ext::Note>(row).map(|n| n.text.as_str()),
        Some("hello!")
    );
}

#[test]
fn a_closure_under_a_mut_row_borrow_has_no_world() {
    let (mut app, id, fns, row) = setup();
    let read = run(&mut app, id, fns.edit, row, fns.read);
    let Err(VmError::Trap(info)) = &read else {
        panic!("{read:?}");
    };
    assert_eq!(info.code, TrapCode::Native(Trap::NoWorld));
    let message = info.message.as_ref().expect("a message").as_str();
    assert!(
        message.contains("borrowed by the row the closure is called on"),
        "{message}"
    );
    let stage = run(&mut app, id, fns.edit, row, fns.stage);
    assert!(matches!(stage, Err(VmError::WorldBorrowed)), "{stage:?}");
    let write = run(&mut app, id, fns.edit, row, fns.write);
    assert!(matches!(write, Err(VmError::WorldBorrowed)), "{write:?}");
    assert_eq!(app.world.resource::<ext::Tally>(), Some(&ext::Tally(0)));
}
