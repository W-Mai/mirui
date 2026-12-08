#![cfg(feature = "std")]
//! Module code run while a frame paints: the runtime is lent to the paint
//! walk and back, and a run through the read entry reads the World but may
//! not change it, neither by an instruction nor by a native call.

use std::rc::Rc;

use mirui::api::NativeApi;
use mirui::app::App;
use mirui::ecs::World;
use mirui::ui::PaintPhaseHost;
use mirvm::format::{CapabilityMask, FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
use mirvm::{FnId, ModuleId, PaintVm, ReadOnlyWrite, Val, VmError, VmPaintHost, VmRuntime};

mod ext {
    use std::cell::Cell;

    use mirui::ecs::World;

    pub struct Marker(pub i32);

    thread_local! {
        /// The function [`nest`] calls back into.
        pub static NESTED: Cell<Option<(mirvm::ModuleId, mirvm::FnId)>> = const { Cell::new(None) };
    }

    /// The marker's value.
    #[mirui::native(namespace = "paintread", path = "")]
    pub fn marker(world: &World) -> i32 {
        world.resource::<Marker>().map_or(-1, |m| m.0)
    }

    /// Bump the marker.
    #[mirui::native(namespace = "paintread", path = "")]
    pub fn bump(world: &mut World) {
        if let Some(m) = world.resource_mut::<Marker>() {
            m.0 += 1;
        }
    }

    /// Run [`NESTED`] through the read entry again: 1 when it is refused as
    /// a re-entry.
    #[mirui::native(namespace = "paintread", path = "")]
    pub fn nest(world: &World) -> i32 {
        let Some((module, func)) = NESTED.with(Cell::get) else {
            return -1;
        };
        let mut out = [mirvm::Val::UNIT];
        match mirvm::VmRuntime::call_slots_read(world, module, func, &[], &mut out) {
            Err(mirvm::VmError::Reentrancy) => 1,
            _ => 0,
        }
    }

    mirui::native_manifest! {
        pub PaintRead;
        namespace = "paintread";
        version = 1;
        fns: [marker, bump, nest];
    }
}

struct Fns {
    read: FnId,
    write_native: FnId,
    write_op: FnId,
    nest: FnId,
}

fn module() -> (Vec<u8>, Fns) {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let v_str = b.add_str("v");
    let comp = b.add_component(
        "Tag",
        vec![mirvm::format::ComponentFieldSchema {
            name_str_idx: v_str,
            ty_tag: mirvm::val::ValTag::I32 as u8,
            enum_hash: 0,
            default_val: Val::i32(0),
        }],
    );
    let dep = b.add_native_dependency("paintread", 1, ext::PaintRead::description().fingerprint);
    let marker = b.add_native_import(dep, 0, 0, 1);
    let bump = b.add_native_import(dep, 1, 0, 0);
    let nest = b.add_native_import(dep, 2, 0, 1);
    let slots = FunctionSlots {
        param_slots: 0,
        ret_slots: 1,
        local_slots: 0,
        max_stack: 4,
    };
    let mut add =
        |name, code| FnId(b.add_function_slots(name, FunctionFlags::SCOPED_STRINGS, slots, code));
    let fns = Fns {
        read: add(
            "read",
            vec![Inst::new(Op::NativeCall, 0, marker), Inst::op(Op::Ret)],
        ),
        write_native: add(
            "write_native",
            vec![
                Inst::new(Op::NativeCall, 0, bump),
                Inst::new(Op::PushSmallI32, 0, 0),
                Inst::op(Op::Ret),
            ],
        ),
        // Store a local component field: a world write a paint function may not make.
        write_op: add(
            "write_op",
            vec![
                Inst::new(Op::PushSmallI32, 0, 0),
                Inst::new(Op::PushSmallI32, 0, 0),
                Inst::new(Op::LocalCompStoreField, 0, comp),
                Inst::new(Op::PushSmallI32, 0, 0),
                Inst::op(Op::Ret),
            ],
        ),
        nest: add(
            "nest",
            vec![Inst::new(Op::NativeCall, 0, nest), Inst::op(Op::Ret)],
        ),
    };
    (b.encode(), fns)
}

fn load(world: &mut World) -> (ModuleId, Fns) {
    let (bytes, fns) = module();
    world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext::PaintRead>()
            .unwrap(),
    );
    let id = VmRuntime::load_mrvm(world, Rc::from(bytes)).expect("load");
    world.insert_resource(ext::Marker(5));
    (id, fns)
}

fn marker(world: &World) -> i32 {
    world.resource::<ext::Marker>().unwrap().0
}

#[test]
fn a_read_run_reads_and_refuses_writes() {
    let mut app = App::headless(16, 16);
    let world = &mut app.world;
    let (id, fns) = load(world);
    VmPaintHost::before_paint(world);
    assert!(world.resource::<VmRuntime>().is_none(), "lent to the walk");

    let mut out = [Val::UNIT];
    let read = |world: &World, func, out: &mut [Val]| {
        VmRuntime::call_slots_read(world, id, func, &[], out)
    };
    read(world, fns.read, &mut out).unwrap();
    assert_eq!(out[0].as_i32(), Ok(5));

    assert!(matches!(
        read(world, fns.write_native, &mut out),
        Err(VmError::ReadOnly(ReadOnlyWrite::World))
    ));
    assert_eq!(marker(world), 5, "the native did not run its write");
    assert!(matches!(
        read(world, fns.write_op, &mut out),
        Err(VmError::ReadOnly(ReadOnlyWrite::World))
    ));
    // The runtime is not left read-only after a refused run.
    read(world, fns.read, &mut out).unwrap();
    assert_eq!(out[0].as_i32(), Ok(5));

    // A native that runs the read entry again is told so; the outer run
    // goes on.
    ext::NESTED.with(|n| n.set(Some((id, fns.read))));
    read(world, fns.nest, &mut out).unwrap();
    assert_eq!(out[0].as_i32(), Ok(1));

    VmPaintHost::after_paint(world);
    assert!(world.resource::<VmRuntime>().is_some(), "given back");
    assert!(matches!(
        read(world, fns.read, &mut out),
        Err(VmError::ModuleNotFound)
    ));

    // Outside paint the same function writes.
    VmRuntime::call_slots(world, id, fns.write_native, &[], &mut out).unwrap();
    assert_eq!(marker(world), 6);
}

#[test]
fn without_a_runtime_the_host_does_nothing() {
    let mut world = World::new();
    VmPaintHost::before_paint(&mut world);
    assert!(world.resource::<PaintVm>().is_none());
    let mut out = [Val::UNIT];
    assert!(matches!(
        VmRuntime::call_slots_read(&world, ModuleId(0), FnId(0), &[], &mut out),
        Err(VmError::ModuleNotFound)
    ));
    VmPaintHost::after_paint(&mut world);
    assert!(world.resource::<VmRuntime>().is_none());
}

#[test]
fn each_frame_lends_the_runtime_and_takes_it_back() {
    let mut app = App::headless(16, 16);
    load(&mut app.world);
    app.with_default_systems();
    app.spawn_root().id();
    for _ in 0..3 {
        app.render().unwrap();
        assert!(app.world.resource::<VmRuntime>().is_some());
        let paint = app.world.resource::<PaintVm>().expect("the host ran");
        assert!(!paint.is_lent());
    }
}
