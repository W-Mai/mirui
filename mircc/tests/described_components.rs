//! Typed `#[system]` queries over components a native API describes: the
//! VM iterates and filters on the native type, reads and writes fields in
//! place, and leaves the world as the native build of the same systems.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirvm::runtime::{MirvmAppExt, VmRuntime};

mod ext_comp {
    use mirui::types::Fixed;

    /// A component a native extension describes.
    #[mirui::component]
    #[mirui::native(namespace = "ext_comp", component)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Gauge {
        pub level: i32,
        pub rate: Fixed,
        pub on: bool,
    }

    #[mirui::native]
    impl Gauge {
        pub fn bump(&mut self, n: i32) {
            self.level += n;
        }

        pub fn doubled(&self) -> i32 {
            self.level * 2
        }
    }

    /// A marker component, for `without`.
    #[mirui::component]
    #[mirui::native(namespace = "ext_comp", component)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Frozen;

    /// Where `tally` writes, on one entity.
    #[mirui::component]
    #[mirui::native(namespace = "ext_comp", component)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Total {
        pub sum: i32,
        pub count: u32,
    }

    mirui::native_manifest! {
        pub ExtComp;
        namespace = "ext_comp";
        version = 1;
        types: [Gauge, Frozen, Total];
        impls: [Gauge];
        components: [Gauge, Frozen, Total];
    }
}

use ext_comp::{Frozen, Gauge, Total};

/// The native build of [`SOURCE`].
#[mirui::module]
mod native {
    use super::ext_comp::{Frozen, Gauge, Total};
    use mirui::prelude::*;

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column (id: "sum") {
                View (id: "a")
                View (id: "b")
                View (id: "c")
            }
        }
    }

    #[system(export)]
    pub fn step(q: query!(mut Gauge; without Frozen;)) {
        for g in q {
            g.level += 3;
            if g.level > 7 {
                g.on = false;
            }
            g.rate += Fixed::ONE;
            g.bump(2);
        }
    }

    #[system(export)]
    pub fn tally(gauges: query!(Gauge), out: query!(mut Total)) {
        let mut sum = 0;
        let mut count = 0;
        for g in gauges {
            count += 1;
            if g.on {
                sum += g.doubled();
            }
        }
        for t in out {
            t.sum = sum;
            t.count = count;
        }
    }
}

/// The same systems for the VM: the components come from `ext_comp`.
const SOURCE: &str = r#"
    use ext_comp::{Frozen, Gauge, Total};

    #[compose(export)]
    fn panel() -> Entity {
        ui! {
            Column (id: "sum") {
                View (id: "a")
                View (id: "b")
                View (id: "c")
            }
        }
    }

    #[system(export)]
    fn step(q: query!(mut Gauge; without Frozen;)) {
        for g in q {
            g.level += 3;
            if g.level > 7 {
                g.on = false;
            }
            g.rate += Fixed::ONE;
            g.bump(2);
        }
    }

    #[system(export)]
    fn tally(gauges: query!(Gauge), out: query!(mut Total)) {
        let mut sum = 0;
        let mut count = 0;
        for g in gauges {
            count += 1;
            if g.on {
                sum += g.doubled();
            }
        }
        for t in out {
            t.sum = sum;
            t.count = count;
        }
    }
"#;

mod support;
use support::Headless;

/// Counts the allocations of the measuring thread (tests run in parallel).
struct CountingAlloc;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn note_alloc() {
    if TRACK.with(Cell::get) {
        ALLOCS.with(|n| n.set(n.get() + 1));
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_alloc();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_alloc();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_allocs(f: impl FnOnce()) -> usize {
    ALLOCS.with(|n| n.set(0));
    TRACK.with(|t| t.set(true));
    f();
    TRACK.with(|t| t.set(false));
    ALLOCS.with(Cell::get)
}

fn entity(world: &World, id: &str) -> Entity {
    world.find_by_id(id).unwrap()
}

/// Put the components on the panel's entities.
fn seed(world: &mut World) {
    let gauges = [
        ("a", 0, Fixed::ZERO, true, false),
        ("b", 4, Fixed::ONE, true, false),
        ("c", 1, Fixed::from_int(5), true, true),
    ];
    for (id, level, rate, on, frozen) in gauges {
        let e = entity(world, id);
        world.insert(e, Gauge { level, rate, on });
        if frozen {
            world.insert(e, Frozen);
        }
    }
    let sum = entity(world, "sum");
    world.insert(sum, Total { sum: -1, count: 0 });
}

fn state(world: &World) -> (Vec<Gauge>, Total) {
    let gauges = ["a", "b", "c"]
        .iter()
        .map(|id| *world.get::<Gauge>(entity(world, id)).unwrap())
        .collect();
    (gauges, *world.get::<Total>(entity(world, "sum")).unwrap())
}

fn vm_app(compiler: &Compiler) -> (Headless, mirvm::ModuleHandle) {
    let out = compiler
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app: Headless = App::headless(64, 48);
    app.with_default_widgets();
    match app.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt.registry.register_native::<ext_comp::ExtComp>().unwrap(),
        None => app.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext_comp::ExtComp>()
                .unwrap(),
        ),
    }
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).expect("load");
    VmRuntime::mount(&mut app.world, root, handle.id(), "panel", &[]).expect("mount");
    app.step();
    seed(&mut app.world);
    (app, handle)
}

fn compiler() -> Compiler {
    use mirui::api::NativeApi;
    Compiler::new()
        .with_new_pipeline()
        .with_api(ext_comp::ExtComp::description())
}

#[test]
fn described_component_queries_match_native() {
    let mut native: Headless = App::headless(64, 48);
    native.with_default_widgets();
    let root = native.spawn_root().id();
    native.compose(root, native::panel());
    native.step();
    seed(&mut native.world);
    native.add_system(native::step::system());
    native.add_system(native::tally::system());

    let (mut vm, module) = vm_app(&compiler());
    vm.add_system(module.system("step").unwrap());
    vm.add_system(module.system("tally").unwrap());

    for frame in 0..3 {
        native.step();
        vm.step();
        assert_eq!(state(&native.world), state(&vm.world), "frame {frame}");
    }
    let (gauges, total) = state(&vm.world);
    // a: 0 → 5 → 10 → 15, b: 4 → 9 → ..., c is frozen.
    assert_eq!(gauges[0].level, 15);
    assert!(!gauges[0].on);
    assert_eq!(gauges[0].rate, Fixed::from_int(3));
    assert_eq!(
        gauges[2],
        Gauge {
            level: 1,
            rate: Fixed::from_int(5),
            on: true
        }
    );
    assert_eq!(total, Total { sum: 2, count: 3 });
}

/// Queries name the described components by their `ComponentQuery`
/// imports; typed code uses no built-in component operations.
#[test]
fn queries_name_described_components_by_native_import() {
    use mirui_schema::ecs::{BUILTIN_COMP_BIT, NATIVE_COMP_BIT};
    use mirvm::format::{Inst, Op, VerifyLimits, verify_module};
    let out = compiler()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let view = verify_module(&out.mrvm_bytes, &VerifyLimits::default()).unwrap();
    let mut operands = Vec::new();
    for index in 0..view.function_count() {
        let hdr = view.get_function(index).unwrap();
        for bytes in view.function_code(hdr).unwrap().chunks_exact(4) {
            let inst = Inst::from_bytes(bytes.try_into().unwrap()).unwrap();
            assert!(
                !matches!(
                    inst.op,
                    Op::BuiltinCompLoadField | Op::BuiltinCompStoreField | Op::ReadBuiltinRes
                ),
                "{:?}",
                inst.op
            );
            if matches!(inst.op, Op::QueryOpen | Op::QueryWith | Op::QueryWithout) {
                operands.push(inst.imm);
            }
        }
    }
    assert_eq!(operands.len(), 4, "{operands:x?}");
    assert!(
        operands
            .iter()
            .all(|id| id & NATIVE_COMP_BIT != 0 && id & BUILTIN_COMP_BIT == 0)
    );
}

/// A query operand must name a `ComponentQuery` import: the loader rejects
/// one that names another callable of the description.
#[test]
fn a_query_operand_naming_another_import_is_rejected_at_load() {
    use mirui_schema::ecs::NATIVE_COMP_BIT;
    use mirvm::format::{Op, VerifyLimits, verify_module};
    let out = compiler()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut bytes = out.mrvm_bytes.clone();
    let view = verify_module(&out.mrvm_bytes, &VerifyLimits::default()).unwrap();
    let imports = view.native_import_count();
    assert!(imports > 1);
    let open = bytes
        .windows(4)
        .position(|w| {
            w[0] == Op::QueryOpen as u8 && u16::from_le_bytes([w[2], w[3]]) & NATIVE_COMP_BIT != 0
        })
        .unwrap();
    let named: Vec<u16> = (0..view.function_count())
        .flat_map(|f| {
            let hdr = view.get_function(f).unwrap();
            view.function_code(hdr).unwrap().chunks_exact(4)
        })
        .filter(|c| {
            [Op::QueryOpen, Op::QueryWith, Op::QueryWithout]
                .iter()
                .any(|op| c[0] == *op as u8)
        })
        .map(|c| u16::from_le_bytes([c[2], c[3]]) & !NATIVE_COMP_BIT)
        .collect();
    let other = (0..imports).find(|i| !named.contains(i)).unwrap();
    bytes[open + 2..open + 4].copy_from_slice(&(NATIVE_COMP_BIT | other).to_le_bytes());
    let end = bytes.len() - 4;
    let checksum = crc32(&bytes[..end]);
    bytes[end..].copy_from_slice(&checksum.to_le_bytes());
    let module = mirvm::Module::from_mrvm(bytes).expect("verifies: the import exists");
    let mut app: Headless = App::headless(64, 48);
    app.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let error = app.load_module(&module).err();
    assert!(
        matches!(error, Some(mirvm::VmError::ImportNotLinked { index }) if index == other),
        "{error:?}"
    );
}

/// Running the query systems frame after frame allocates nothing and
/// creates no native handles once warmed up.
#[test]
fn query_systems_run_without_allocating() {
    let (mut vm, module) = vm_app(&compiler());
    vm.add_system(module.system("step").unwrap());
    vm.add_system(module.system("tally").unwrap());
    for _ in 0..4 {
        vm.systems.run_all(&mut vm.world).unwrap();
    }
    let handles = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .native_handle_counts();
    let allocs = count_allocs(|| {
        for _ in 0..200 {
            vm.systems.run_all(&mut vm.world).unwrap();
        }
    });
    assert_eq!(allocs, 0);
    assert_eq!(
        vm.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts(),
        handles
    );
    assert_eq!(handles.0, 0);
}

/// CRC-32 (IEEE), the module checksum.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Filters mix module-local and described components either way round.
#[test]
fn filters_mix_local_and_described_components() {
    let source = r#"
        use ext_comp::{Frozen, Gauge, Total};

        #[component]
        struct Tag;

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "sum") {
                    View (id: "a") [Tag]
                    View (id: "b")
                    View (id: "c") [Tag]
                }
            }
        }

        #[system(export)]
        fn step(q: query!(mut Gauge; with Tag;), tagged: query!(Tag; without Frozen;), out: query!(mut Total)) {
            for g in q {
                g.level += 100;
            }
            let mut n = 0;
            for _t in tagged {
                n += 1;
            }
            for t in out {
                t.count = n;
            }
        }
    "#;
    let out = compiler()
        .compile_str(source)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app: Headless = App::headless(64, 48);
    app.with_default_widgets();
    match app.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt.registry.register_native::<ext_comp::ExtComp>().unwrap(),
        None => app.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext_comp::ExtComp>()
                .unwrap(),
        ),
    }
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).expect("load");
    VmRuntime::mount(&mut app.world, root, handle.id(), "panel", &[]).expect("mount");
    app.step();
    seed(&mut app.world);
    app.add_system(handle.system("step").unwrap());
    app.step();
    let (gauges, total) = state(&app.world);
    let levels: Vec<i32> = gauges.iter().map(|g| g.level).collect();
    // a and c carry Tag; c is frozen, so only a counts as tagged.
    assert_eq!(levels, [100, 4, 101]);
    assert_eq!(total.count, 1);
}

/// A row borrowed without `mut` is read-only, as in native code.
#[test]
fn a_shared_row_rejects_writes() {
    let source = r#"
        use ext_comp::Gauge;

        #[system(export)]
        fn step(q: query!(Gauge)) {
            for g in q {
                g.level = 1;
            }
        }
    "#;
    let error = compiler()
        .compile_str(source)
        .expect_err("rejected")
        .to_string();
    assert!(error.contains("M0211"), "{error}");
}
