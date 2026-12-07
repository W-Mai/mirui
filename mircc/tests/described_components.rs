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

    /// A resource typed code changes in place (`res!(mut Meter)`).
    #[mirui::native(namespace = "ext_comp", resource(writable))]
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Meter {
        pub hits: i32,
        pub peak: i32,
    }

    /// An opaque component: rows of it are borrowed where they live.
    #[mirui::component]
    #[mirui::native(namespace = "ext_comp", opaque, component)]
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Ledger {
        entries: [i32; 4],
        next: u32,
    }

    #[mirui::native]
    impl Ledger {
        pub fn record(&mut self, n: i32) {
            if let Some(entry) = self.entries.get_mut((self.next % 4) as usize) {
                *entry = entry.wrapping_add(n);
            }
            self.next = self.next.wrapping_add(1);
        }

        pub fn sum(&self) -> i32 {
            self.entries.iter().fold(0, |a, b| a.wrapping_add(*b))
        }
    }

    mirui::native_manifest! {
        pub ExtComp;
        namespace = "ext_comp";
        version = 1;
        types: [Gauge, Frozen, Total, Meter, Ledger];
        impls: [Gauge, Ledger];
        resources: [Meter];
        components: [Gauge, Frozen, Total, Ledger];
    }
}

use ext_comp::{Frozen, Gauge, Meter, Total};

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

/// Systems that stage inserts and removals of described components and
/// look rows up by entity, built natively and for the VM.
#[mirui::module]
mod native_staged {
    use super::ext_comp::{Frozen, Gauge, Meter, Total};
    use mirui::prelude::*;

    #[system(export)]
    pub fn flip(rows: query!(Entity, Gauge), frozen: query!(Frozen), commands: commands!()) {
        for (e, g) in rows {
            if let Some(_f) = frozen.get(e) {
                commands.remove::<Frozen>(e);
            } else if g.level > 3 {
                commands.insert(e, Frozen);
            }
        }
    }

    #[system(export)]
    pub fn frozen_sum(
        rows: query!(Entity; with Frozen;),
        gauges: query!(Gauge; without Total;),
        out: query!(mut Total),
    ) {
        let mut sum = 0;
        let mut seen = 0;
        for e in rows {
            let Some(g) = gauges.get(e) else {
                continue;
            };
            sum += g.level;
            if let Some(h) = gauges.get(e) {
                seen += h.level;
            } else {
                seen -= 1000;
            }
        }
        for t in out {
            t.sum = sum;
            t.count = seen as u32;
        }
    }

    #[system(export)]
    pub fn reset(rows: query!(Entity; with Total;), commands: commands!()) {
        for e in rows {
            commands.insert(e, Total { sum: 0, count: 0 });
        }
    }

    #[system(export)]
    pub fn meter(q: query!(Gauge), m: res!(mut Meter)) {
        for g in q {
            m.hits += 1;
            if g.level > m.peak {
                m.peak = g.level;
            }
        }
        if m.hits > 5 {
            *m = Meter {
                hits: 0,
                peak: m.peak + 100,
            };
        }
    }
}

const STAGED: &str = r#"
    use ext_comp::{Frozen, Gauge, Meter, Total};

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
    fn flip(rows: query!(Entity, Gauge), frozen: query!(Frozen), commands: commands!()) {
        for (e, g) in rows {
            if let Some(_f) = frozen.get(e) {
                commands.remove::<Frozen>(e);
            } else if g.level > 3 {
                commands.insert(e, Frozen);
            }
        }
    }

    #[system(export)]
    fn frozen_sum(
        rows: query!(Entity; with Frozen;),
        gauges: query!(Gauge; without Total;),
        out: query!(mut Total),
    ) {
        let mut sum = 0;
        let mut seen = 0;
        for e in rows {
            let Some(g) = gauges.get(e) else {
                continue;
            };
            sum += g.level;
            if let Some(h) = gauges.get(e) {
                seen += h.level;
            } else {
                seen -= 1000;
            }
        }
        for t in out {
            t.sum = sum;
            t.count = seen as u32;
        }
    }

    #[system(export)]
    fn reset(rows: query!(Entity; with Total;), commands: commands!()) {
        for e in rows {
            commands.insert(e, Total { sum: 0, count: 0 });
        }
    }

    #[system(export)]
    fn meter(q: query!(Gauge), m: res!(mut Meter)) {
        for g in q {
            m.hits += 1;
            if g.level > m.peak {
                m.peak = g.level;
            }
        }
        if m.hits > 5 {
            *m = Meter {
                hits: 0,
                peak: m.peak + 100,
            };
        }
    }
"#;

fn staged_state(world: &World) -> (Vec<bool>, Total, Option<Meter>) {
    let frozen = ["a", "b", "c"]
        .iter()
        .map(|id| world.get::<Frozen>(entity(world, id)).is_some())
        .collect();
    (
        frozen,
        *world.get::<Total>(entity(world, "sum")).unwrap(),
        world.resource::<Meter>().copied(),
    )
}

/// `commands.insert` / `remove` of a described component and `q.get(e)`
/// leave the world as the native build does.
#[test]
fn described_components_are_staged_and_looked_up_by_entity() {
    const SYSTEMS: [&str; 4] = ["reset", "flip", "frozen_sum", "meter"];
    let mut native: Headless = App::headless(64, 48);
    native.with_default_widgets();
    let root = native.spawn_root().id();
    native.compose(root, native::panel());
    native.step();
    seed(&mut native.world);
    native.add_system(native_staged::reset::system());
    native.add_system(native_staged::flip::system());
    native.add_system(native_staged::frozen_sum::system());
    native.add_system(native_staged::meter::system());
    native.world.insert_resource(Meter::default());

    let (mut vm, _module) = staged_vm(&SYSTEMS);

    let mut seen = Vec::new();
    for frame in 0..4 {
        native.step();
        vm.step();
        assert_eq!(
            staged_state(&native.world),
            staged_state(&vm.world),
            "frame {frame}"
        );
        seen.push(staged_state(&vm.world));
    }
    // b (level 4) is frozen by the first frame's `flip`; c starts frozen
    // and is thawed, then refrozen, ...
    assert!(seen.iter().any(|(_, t, _)| t.sum != 0));
    assert!(seen.windows(2).any(|w| w[0].0 != w[1].0));
    // Three gauges a frame: reset to 0 with the peak raised on frame 2.
    let meters: Vec<Meter> = seen.iter().map(|(_, _, m)| m.unwrap()).collect();
    assert_eq!(meters[0].hits, 3);
    assert_eq!(meters[1], Meter { hits: 0, peak: 104 });
    assert_eq!(meters[2].hits, 3);
}

/// The VM build of [`STAGED`], seeded, running `systems`.
fn staged_vm(systems: &[&str]) -> (Headless, mirvm::ModuleHandle) {
    let out = compiler()
        .compile_str(STAGED)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    match vm.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt.registry.register_native::<ext_comp::ExtComp>().unwrap(),
        None => vm.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext_comp::ExtComp>()
                .unwrap(),
        ),
    }
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    seed(&mut vm.world);
    vm.world.insert_resource(Meter::default());
    for name in systems {
        vm.add_system(handle.system(name).unwrap());
    }
    (vm, handle)
}

/// `q.get(e)` and a `res!(mut T)` resource run frame after frame without
/// allocating.
#[test]
fn lookups_and_resource_writes_run_without_allocating() {
    let (mut vm, _module) = staged_vm(&["frozen_sum", "meter"]);
    for _ in 0..4 {
        vm.systems.run_all(&mut vm.world).unwrap();
    }
    let allocs = count_allocs(|| {
        for _ in 0..200 {
            vm.systems.run_all(&mut vm.world).unwrap();
        }
    });
    assert_eq!(allocs, 0);
    assert!(vm.world.resource::<Meter>().unwrap().peak > 100);
}

/// Only a resource described as writable is taken by `res!(mut ..)`.
#[test]
fn a_read_only_resource_rejects_res_mut() {
    let source = r#"
        use mirui::input::event::focus::FocusState;

        #[system(export)]
        fn step(focus: res!(mut FocusState)) {
            let _ = focus.focused;
        }
    "#;
    let error = compiler()
        .compile_str(source)
        .expect_err("rejected")
        .to_string();
    assert!(error.contains("read-only resource"), "{error}");
}

/// Methods called on rows of an opaque component borrow the component on
/// its entity: frame after frame they change it in place as native code
/// does and create no native handle.
#[test]
fn opaque_row_methods_change_components_in_place() {
    use ext_comp::Ledger;
    const LEDGER: &str = r#"
        use ext_comp::{Ledger, Total};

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
        fn log(q: query!(mut Ledger)) {
            for l in q {
                l.record(3);
            }
        }

        #[system(export)]
        fn tally(q: query!(Ledger), out: query!(mut Total)) {
            let mut sum = 0;
            let mut count = 0;
            for l in q {
                sum += l.sum();
                count += 1;
            }
            for t in out {
                t.sum = sum;
                t.count = count;
            }
        }
    "#;
    let out = compiler()
        .compile_str(LEDGER)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let mut native = Vec::new();
    for (id, start) in [("a", 1), ("b", 5), ("c", -2)] {
        let mut ledger = Ledger::default();
        ledger.record(start);
        let e = entity(&vm.world, id);
        vm.world.insert(e, ledger.clone());
        native.push((e, ledger));
    }
    let sum = entity(&vm.world, "sum");
    vm.world.insert(sum, Total { sum: 0, count: 0 });
    vm.add_system(handle.system("log").unwrap());
    vm.add_system(handle.system("tally").unwrap());
    let before = vm_handles(&vm.world);
    for frame in 0..300 {
        vm.systems.run_all(&mut vm.world).unwrap();
        for (_, ledger) in &mut native {
            ledger.record(3);
        }
        let expected: i32 = native.iter().map(|(_, l)| l.sum()).sum();
        assert_eq!(
            *vm.world.get::<Total>(sum).unwrap(),
            Total {
                sum: expected,
                count: 3
            },
            "frame {frame}"
        );
    }
    for (e, ledger) in &native {
        assert_eq!(vm.world.get::<Ledger>(*e), Some(ledger));
    }
    assert_eq!(vm_handles(&vm.world), before);
    assert_eq!(before.0, 0);
}

/// `Text` rows of the mirui API change in place like the native loop.
#[test]
fn text_rows_change_in_place_like_native() {
    use mirui::ui::widgets::text::Text;
    const RELABEL: &str = r#"
        use mirui::ui::widgets::text::Text;

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "list") {
                    View (id: "a")
                    View (id: "b")
                }
            }
        }

        #[system(export)]
        fn relabel(q: query!(mut Text)) {
            for t in q {
                if t.has_valid_content() {
                    let _ = t.try_set_str("tick");
                }
            }
        }
    "#;
    let out = compiler()
        .compile_str(RELABEL)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(VmRuntime::new());
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let mut native = Vec::new();
    for (id, text) in [
        ("a", Text::new("one")),
        ("b", Text::new_bounded(8).unwrap()),
    ] {
        let e = entity(&vm.world, id);
        vm.world.insert(e, text.clone());
        native.push((e, text));
    }
    vm.add_system(handle.system("relabel").unwrap());
    let before = vm_handles(&vm.world);
    for _ in 0..300 {
        vm.systems.run_all(&mut vm.world).unwrap();
        for (_, t) in &mut native {
            if t.has_valid_content() {
                let _ = t.try_set_str("tick");
            }
        }
    }
    for (e, text) in &native {
        let vm_text = vm.world.get::<Text>(*e).unwrap();
        assert_eq!(vm_text.resolve(None), text.resolve(None));
        assert_eq!(vm_text.has_valid_content(), text.has_valid_content());
    }
    assert_eq!(vm_handles(&vm.world), before);
}

/// A bounded text binding of typed code formats into a scoped string and
/// commits it with `set_bounded_text`; neither side allocates per frame.
#[test]
fn bounded_text_updates_allocate_nothing_like_native() {
    use mirui::ui::widgets::Text;
    const TICKER: &str = r#"
        use ext_comp::Total;
        use mirui::ui::property::set_bounded_text;

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "list") {
                    View (id: "a")
                }
            }
        }

        #[system(export)]
        fn tick(q: query!(Entity, mut Total)) {
            for (e, t) in q {
                t.sum += 1;
                set_bounded_text(e, 8, &format!("n {}", t.sum % 1000));
            }
        }
    "#;
    let out = compiler()
        .compile_str(TICKER)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let a = entity(&vm.world, "a");
    vm.world.insert(a, ext_comp::Total { sum: 0, count: 0 });
    vm.world.insert(a, Text::new_bounded(8).unwrap());
    let native = mirui::__macro_support::WidgetBuilder::new(&mut vm.world).id();
    vm.world.insert(native, Text::new_bounded(8).unwrap());
    vm.add_system(handle.system("tick").unwrap());
    // Warm up: the first runs size the VM's scoped string storage.
    for _ in 0..4 {
        vm.systems.run_all(&mut vm.world).unwrap();
    }
    let vm_allocs = count_allocs(|| {
        for _ in 0..300 {
            vm.systems.run_all(&mut vm.world).unwrap();
        }
    });
    let mut n = 4;
    let native_allocs = count_allocs(|| {
        for _ in 0..300 {
            n += 1;
            mirui::__macro_support::with_world_scope(&mut vm.world, || {
                mirui::ui::property::apply_bounded_text::<8>(
                    native,
                    format_args!("n {}", n % 1000),
                );
            });
        }
    });
    let text = |e| vm.world.get::<Text>(e).unwrap().resolve(None).into_owned();
    assert_eq!(text(a), text(native));
    assert_eq!((vm_allocs, native_allocs), (0, 0));
}

fn vm_handles(world: &World) -> (usize, usize) {
    world
        .resource::<VmRuntime>()
        .unwrap()
        .native_handle_counts()
}

/// Typed code installs a widget's `ui!` transitions and presence through
/// the described slice functions; the elements cross by reference and land
/// as the native call of the same functions leaves them.
#[test]
fn ui_transitions_and_presence_install_like_native() {
    use mirui::anim::{AnimSlot, Presence, PresencePhase, Transition, ease};
    use mirui::anim::{EntityPresence, EntityTransitions};
    const INSTALL: &str = r#"
        use ext_comp::Total;
        use mirui::prelude::*;
        use mirui::anim::{AnimSlot, Presence, PresencePhase, ease};
        use mirui::ui::style::{install_ui_presence, install_ui_transitions};

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "list") {
                    View (id: "a")
                }
            }
        }

        #[system(export)]
        fn install(q: query!(Entity, Total)) {
            for (e, t) in q {
                install_ui_transitions(e, &[
                    (AnimSlot::BgColor, SNAPPY),
                    (AnimSlot::TranslateX, Transition::tween((120 + t.sum) as u16, &ease::OUT)),
                ]);
                install_ui_presence(e, &[
                    (PresencePhase::Enter, Presence::new(SNAPPY).fade()),
                    (PresencePhase::Exit, Transition::spring(200, Fixed::from_int(0)).slide_px(0, 8)),
                ]);
            }
        }
    "#;
    let out = compiler()
        .compile_str(INSTALL)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let a = entity(&vm.world, "a");
    vm.world.insert(a, ext_comp::Total { sum: 5, count: 0 });
    vm.add_system(handle.system("install").unwrap());
    vm.systems.run_all(&mut vm.world).unwrap();

    let native = mirui::__macro_support::WidgetBuilder::new(&mut vm.world).id();
    mirui::ui::style::install_ui_transitions(
        &mut vm.world,
        native,
        &[
            (AnimSlot::BgColor, mirui::prelude::SNAPPY),
            (AnimSlot::TranslateX, Transition::tween(125, &ease::OUT)),
        ],
    );
    mirui::ui::style::install_ui_presence(
        &mut vm.world,
        native,
        &[
            (
                PresencePhase::Enter,
                Presence::new(mirui::prelude::SNAPPY).fade(),
            ),
            (
                PresencePhase::Exit,
                Transition::spring(200, Fixed::from_int(0)).slide_px(0, 8),
            ),
        ],
    );
    let transitions = |e| format!("{:?}", vm.world.get::<EntityTransitions>(e).unwrap());
    let presence = |e| format!("{:?}", vm.world.get::<EntityPresence>(e).unwrap());
    assert_eq!(transitions(a), transitions(native));
    assert_eq!(presence(a), presence(native));
}

/// Typed code builds a text widget's and a labelled widget's `Text` with
/// the construction steps the native `ui!` expansion calls, and leaves the
/// same components.
#[test]
fn text_construction_steps_run_like_native() {
    use mirui::__macro_support::widget::{
        insert_bounded_label, insert_bounded_text, insert_label, insert_text, insert_text_paragraph,
    };
    use mirui::ui::widgets::{ParagraphStyle, Text};
    const STEPS: &str = r#"
        use ext_comp::Total;
        use mirui::prelude::*;
        use mirui::ui::widgets::ParagraphStyle;
        use mirui::__macro_support::widget::{
            insert_bounded_label, insert_bounded_text, insert_label, insert_text,
            insert_text_paragraph,
        };

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "list") {
                    View (id: "a")
                    View (id: "b")
                    View (id: "c")
                    View (id: "d")
                    View (id: "e")
                }
            }
        }

        #[system(export)]
        fn build(q: query!(Entity, Total)) {
            for (e, t) in q {
                match t.count {
                    0 => insert_text(e, String::from("plain")),
                    1 => insert_text_paragraph(e, format!("n {}", t.sum), ParagraphStyle::label()),
                    2 => insert_label(e, String::from("ok")),
                    3 => insert_bounded_text(e, 12, None).unwrap(),
                    _ => insert_bounded_label(e, 6, Some(ParagraphStyle::default())).unwrap(),
                }
            }
        }
    "#;
    let out = compiler()
        .compile_str(STEPS)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let ids = ["a", "b", "c", "d", "e"];
    for (count, id) in ids.iter().enumerate() {
        let e = entity(&vm.world, id);
        vm.world.insert(
            e,
            ext_comp::Total {
                sum: 7,
                count: count as u32,
            },
        );
    }
    vm.add_system(handle.system("build").unwrap());
    vm.systems.run_all(&mut vm.world).unwrap();

    let w = &mut vm.world;
    let native: Vec<Entity> = (0..5)
        .map(|_| mirui::__macro_support::WidgetBuilder::new(w).id())
        .collect();
    insert_text(w, native[0], "plain".into());
    insert_text_paragraph(
        w,
        native[1],
        format!("n {}", 7).into(),
        ParagraphStyle::label(),
    );
    insert_label(w, native[2], "ok".into());
    insert_bounded_text(w, native[3], 12, None).unwrap();
    insert_bounded_label(w, native[4], 6, Some(ParagraphStyle::default())).unwrap();
    let shape = |w: &World, e| {
        let t = w.get::<Text>(e).unwrap();
        (
            t.resolve(None).into_owned(),
            t.paragraph().clone(),
            t.capacity(),
            t.has_valid_content(),
            t.last_content_error(),
        )
    };
    for (id, n) in ids.iter().zip(&native) {
        let e = entity(&vm.world, id);
        assert_eq!(shape(&vm.world, e), shape(&vm.world, *n), "{id}");
    }
}

/// The erased page setters from a typed system: a module enum route, an
/// `i32` route, a route cleared by a turbofished `None`, and the
/// transitions of a page view and a navigation stack, as native calls
/// leave them.
#[test]
fn erased_page_setters_run_like_native() {
    use mirui::api::DynValue;
    use mirui::prelude::SNAPPY;
    use mirui::ui::widgets::navigation::NavigationStack;
    use mirui::ui::widgets::page_view::PageView;
    use mirui::ui::widgets::{PageDirection, PageTransition};
    type Route = DynValue<0>;
    const STEPS: &str = r#"
        use ext_comp::Total;
        use mirui::prelude::*;
        use mirui::ui::widgets::{
            PageDirection, PageTransition, set_page, set_page_transition, set_stack_transition,
        };

        enum Tab {
            Home,
            Feed(i32),
        }

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "list") {
                    View (id: "a")
                    View (id: "b")
                    View (id: "c")
                    View (id: "d")
                    View (id: "e")
                    View (id: "f")
                    View (id: "g")
                }
            }
        }

        #[system(export)]
        fn route(q: query!(Entity, Total)) {
            for (e, t) in q {
                match t.count {
                    0 | 1 => set_page(e, Some(Tab::Feed(t.sum))),
                    2 => set_page(e, Some(Tab::Home)),
                    3 => set_page::<Tab>(e, None),
                    4 => set_page(e, Some(t.sum)),
                    5 => set_page_transition::<Tab>(e, PageTransition::fade(SNAPPY)),
                    _ => set_stack_transition::<Tab>(
                        e,
                        PageTransition::slide(SNAPPY).with_direction(PageDirection::Backward),
                    ),
                }
            }
        }
    "#;
    let out = compiler()
        .compile_str(STEPS)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let ids = ["a", "b", "c", "d", "e", "f", "g"];
    for (count, id) in ids.iter().enumerate() {
        let e = entity(&vm.world, id);
        vm.world.insert(
            e,
            ext_comp::Total {
                sum: 7,
                count: count as u32,
            },
        );
        if count == 6 {
            vm.world.insert(e, NavigationStack::<Route>::default());
        } else {
            vm.world
                .insert(e, PageView::new(Route::from_raw(&[u64::MAX])));
        }
    }
    vm.add_system(handle.system("route").unwrap());
    vm.systems.run_all(&mut vm.world).unwrap();

    let page = |id: &str| {
        let w = &vm.world;
        let view = w.get::<PageView<Route>>(entity(w, id)).unwrap();
        (view.page, view.transition)
    };
    let (a, b, c, d, e, f) = (
        page("a"),
        page("b"),
        page("c"),
        page("d"),
        page("e"),
        page("f"),
    );
    let unset = Some(Route::from_raw(&[u64::MAX]));
    assert!(a.0.is_some() && a.0 != unset);
    assert_eq!(a.0, b.0, "the same route twice");
    assert!(c.0.is_some() && c.0 != unset && c.0 != a.0);
    assert_eq!(d.0, None);
    assert_eq!(e.0.map(|r| r.raw()[0]), Some(mirvm::Val::i32(7).to_bits()));
    assert_eq!(f.0, unset);

    let w = &mut vm.world;
    let native = mirui::__macro_support::WidgetBuilder::new(w).id();
    w.insert(native, PageView::new(Route::from_raw(&[u64::MAX])));
    mirui::ui::widgets::set_page_transition::<Route>(w, native, PageTransition::fade(SNAPPY));
    assert!(f.1 == w.get::<PageView<Route>>(native).unwrap().transition);
    assert!(f.1 != PageTransition::None);
    let stack = mirui::__macro_support::WidgetBuilder::new(w).id();
    w.insert(stack, NavigationStack::<Route>::default());
    mirui::ui::widgets::set_stack_transition::<Route>(
        w,
        stack,
        PageTransition::slide(SNAPPY).with_direction(PageDirection::Backward),
    );
    let g = entity(w, "g");
    assert!(
        w.get::<NavigationStack<Route>>(g).unwrap().transition
            == w.get::<NavigationStack<Route>>(stack).unwrap().transition
    );
}

/// A module type holding a string cannot fill an erased type parameter
/// (a native route may be any `Clone + PartialEq` type): the native would
/// copy its handle without owning it, so the compiler says to route by a
/// plain key instead.
#[test]
fn an_erased_route_holding_a_string_is_rejected() {
    const BAD: &str = r#"
        use ext_comp::Total;
        use mirui::prelude::*;
        use mirui::ui::widgets::set_page;

        struct Named {
            name: String,
        }

        #[system(export)]
        fn route(q: query!(Entity, Total)) {
            for (e, _t) in q {
                set_page(e, Some(Named { name: String::from("home") }));
            }
        }
    "#;
    let err = compiler()
        .compile_str(BAD)
        .expect_err("a string route compiles")
        .to_string();
    assert!(err.contains("M0328"), "{err}");
    assert!(err.contains("keeps its argument as plain slots"), "{err}");
    assert!(err.contains("help:") && err.contains("`u32` id"), "{err}");
}

/// A string literal a typed `ui!` gives a `Text` or a labelled widget
/// crosses as owned text so unloading the module does not leak into the
/// process-wide static string interner.
#[test]
fn literal_texts_mount_without_leaking_static_strings() {
    use mirui::ui::widgets::{Text, TextContent};
    use std::borrow::Cow;
    const TEXTS: &str = r#"
        use mirui::prelude::*;

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column {
                    Text ("__ui_lit_hello__")
                    Button ("__ui_lit_ok__")
                }
            }
        }
    "#;
    let out = compiler()
        .compile_str(TEXTS)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let mut texts = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some(text) = vm.world.get::<Text>(e) {
            match text.content() {
                TextContent::Plain(Cow::Owned(s)) => texts.push(s.clone()),
                _ => panic!("{:?} should be Cow::Owned", text.resolve(None)),
            }
        }
        if let Some(children) = vm.world.get::<mirui::ui::Children>(e) {
            stack.extend(children.0.iter().rev());
        }
    }
    assert_eq!(texts, ["__ui_lit_hello__", "__ui_lit_ok__"]);
    assert!(!VmRuntime::has_interned_static_str("__ui_lit_hello__"));
    assert!(!VmRuntime::has_interned_static_str("__ui_lit_ok__"));
}

/// The described constants and constructors of transform and style value
/// types from typed code: `TransformOrigin` in a `ui!` and `Transform3D`
/// and `FontSize` in a system, as native code builds them.
#[test]
fn transform_value_types_build_like_native() {
    use mirui::types::{Fixed, Transform3D};
    use mirui::ui::widgets::transform_3d::TransformOrigin;
    const VALUES: &str = r#"
        use ext_comp::Gauge;
        use mirui::prelude::*;
        use mirui::types::Transform3D;
        use mirui::ui::style::typography::FontSize;
        use mirui::ui::widgets::transform_3d::TransformOrigin;

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column {
                    View (width: 4, height: 4, rotate: 10, origin: TransformOrigin::CENTRE)
                    View (width: 4, height: 4, rotate: 10, origin: TransformOrigin::new(1, 0))
                    View (width: 4, height: 4, rotate: 10, origin: TransformOrigin::TOP_LEFT)
                }
            }
        }

        #[system(export)]
        fn probe(q: query!(mut Gauge)) {
            for g in q {
                let t = Transform3D::scale(Fixed::from_int(2), Fixed::ONE)
                    .compose(&Transform3D::rotate_y_deg(Fixed::from_int(g.level)));
                g.on = !t.is_identity() && Transform3D::IDENTITY.is_identity() && t.inverse().is_some();
                g.rate = TransformOrigin::new(1, 0).x + TransformOrigin::CENTRE.y;
                g.level = match FontSize::pixels(0) {
                    FontSize::Pixels(n) => n as i32,
                    _ => -1,
                };
            }
        }
    "#;
    let out = compiler()
        .compile_str(VALUES)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    let mut origins = Vec::new();
    let mut probe = None;
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some(origin) = vm.world.get::<TransformOrigin>(e) {
            origins.push(*origin);
            probe = Some(e);
        }
        if let Some(children) = vm.world.get::<mirui::ui::Children>(e) {
            stack.extend(children.0.iter().rev());
        }
    }
    // `CENTRE` is the default origin, which the property leaves absent.
    assert_eq!(
        origins,
        [TransformOrigin::new(1, 0), TransformOrigin::TOP_LEFT]
    );

    // A system's query sees the widgets the module mounted.
    let probe = probe.unwrap();
    let start = Gauge {
        level: 30,
        rate: Fixed::ZERO,
        on: false,
    };
    vm.world.insert(probe, start);
    vm.add_system(handle.system("probe").unwrap());
    vm.systems.run_all(&mut vm.world).unwrap();
    let t = Transform3D::scale(Fixed::from_int(2), Fixed::ONE)
        .compose(&Transform3D::rotate_y_deg(Fixed::from_int(30)));
    let expected = Gauge {
        level: 1,
        rate: TransformOrigin::new(1, 0).x + TransformOrigin::CENTRE.y,
        on: !t.is_identity() && t.inverse().is_some(),
    };
    assert!(expected.on);
    assert_eq!(*vm.world.get::<Gauge>(probe).unwrap(), expected);
}

/// The erased insert steps of the page widgets from a typed system: each
/// leaves the default component the native `ui!` starts from.
#[test]
fn erased_page_inserts_run_like_native() {
    use mirui::api::DynValue;
    use mirui::ui::widgets::navigation::NavigationStack;
    use mirui::ui::widgets::page_view::PageView;
    use mirui::ui::widgets::{PageTransition, insert_navigation_stack, insert_page_view};
    type Route = DynValue<0>;
    const STEPS: &str = r#"
        use ext_comp::Total;
        use mirui::prelude::*;
        use mirui::ui::widgets::{insert_navigation_stack, insert_page_view};

        enum Tab {
            Home,
            Feed(i32),
        }

        #[compose(export)]
        fn panel() -> Entity {
            ui! {
                Column (id: "list") {
                    View (id: "a")
                    View (id: "b")
                }
            }
        }

        #[system(export)]
        fn insert(q: query!(Entity, Total)) {
            for (e, t) in q {
                if t.count == 0 {
                    insert_page_view::<Tab>(e);
                } else {
                    insert_navigation_stack::<Tab>(e);
                }
            }
        }
    "#;
    let out = compiler()
        .compile_str(STEPS)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_comp::ExtComp>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.step();
    for (count, id) in ["a", "b"].iter().enumerate() {
        let e = entity(&vm.world, id);
        let count = count as u32;
        vm.world.insert(e, ext_comp::Total { sum: 0, count });
    }
    vm.add_system(handle.system("insert").unwrap());
    vm.systems.run_all(&mut vm.world).unwrap();

    let w = &mut vm.world;
    let (a, b) = (entity(w, "a"), entity(w, "b"));
    let native = mirui::__macro_support::WidgetBuilder::new(w).id();
    insert_page_view::<Route>(w, native);
    insert_navigation_stack::<Route>(w, native);
    let view = w.get::<PageView<Route>>(a).unwrap();
    let expected = w.get::<PageView<Route>>(native).unwrap();
    assert_eq!(view.page, expected.page);
    assert!(view.transition == expected.transition && view.transition == PageTransition::None);
    let stack = w.get::<NavigationStack<Route>>(b).unwrap();
    assert!(stack.path.is_none() && stack.transition == PageTransition::None);
    assert!(w.get::<NavigationStack<Route>>(a).is_none());
    assert!(w.get::<PageView<Route>>(b).is_none());
}

/// Typed code can call `Theme::id().as_str()`, `Theme::name()`,
/// `Theme::description()`, `Theme::info()`, `ThemeId::new()`, construct
/// `ParagraphStyle` with struct-update fields, and use `Fixed64` `+`/`-`.
#[test]
fn theme_id_as_str_paragraph_fields_and_fixed64_match_native() {
    use mirui::types::Fixed64;
    use mirui::ui::theme::Theme;
    use mirui::ui::widgets::{Text, TextAlign, TextVerticalAlign, TextWrap};

    const SRC: &str = r#"
        use mirui::prelude::*;
        use mirui::types::Fixed64;
        use mirui::ui::theme::{Theme, ThemeId};
        use mirui::ui::widgets::{ParagraphStyle, Text, TextAlign, TextVerticalAlign, TextWrap};

        fn compact_label() -> ParagraphStyle {
            ParagraphStyle {
                wrap: TextWrap::NoWrap,
                align: TextAlign::Center,
                vertical_align: TextVerticalAlign::Center,
                max_lines: Some(1),
                ..ParagraphStyle::default()
            }
        }

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column {
                    Text ("init", id: "out", paragraph: compact_label())
                }
            }
        }

        #[system(export)]
        pub fn report(theme: res!(Theme), q: query!(Entity, mut Text)) {
            let is_light = theme.id().as_str() == "light";
            let same_const = theme.id().as_str() == ThemeId::new("light").as_str();
            let info = theme.info();
            let delta = (Fixed64::from_int(10) + Fixed64::from_int(5) - Fixed64::from_int(3)).to_int();
            let msg = format!(
                "{}|{}|{}|{}|{}|{}|{}",
                theme.id().as_str(),
                theme.name(),
                theme.description(),
                info.id.as_str(),
                is_light,
                same_const,
                delta,
            );
            for (_e, mut text) in q {
                let _ = text.try_set_str(&msg);
            }
        }
    "#;

    let out = compiler()
        .compile_str(SRC)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    vm.world.insert_resource(Theme::light());
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.add_system(handle.system("report").unwrap());
    vm.step();

    let out_e = entity(&vm.world, "out");
    let text = vm.world.get::<Text>(out_e).unwrap();
    let light = Theme::light();
    let delta = (Fixed64::from_int(10) + Fixed64::from_int(5) - Fixed64::from_int(3)).to_int();
    let expected = format!(
        "{}|{}|{}|{}|true|true|{}",
        light.id().as_str(),
        light.name(),
        light.description(),
        light.info().id.as_str(),
        delta
    );
    assert_eq!(text.resolve(None).as_ref(), expected);
    assert_eq!(text.paragraph().wrap, TextWrap::NoWrap);
    assert_eq!(text.paragraph().align, TextAlign::Center);
    assert_eq!(text.paragraph().vertical_align, TextVerticalAlign::Center);
    assert_eq!(text.paragraph().max_lines, Some(1));
}

#[test]
fn text_layout_capacity_const_and_limits_match_native() {
    const SRC: &str = r#"
        use mirui::prelude::*;
        use mirui::text::{TextLayoutBuffer, TextLayoutCapacity, TextLayoutLimits, WorkspaceCapacity};
        use mirui::ui::widgets::Text;

        const TEXT_LAYOUT_CAPACITY: TextLayoutCapacity = TextLayoutCapacity {
            layout_slots: 33,
            measurements: 33,
            lines: 32,
            runs: 32,
            glyphs: 384,
            carets: 448,
            workspace: WorkspaceCapacity {
                runs: 16,
                glyphs: 32,
                scratch_glyphs: 32,
                lines: 8,
            },
        };

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column {
                    Text ("init", id: "out")
                }
            }
        }

        #[system(export)]
        pub fn report(q: query!(Entity, mut Text)) {
            let cap = TEXT_LAYOUT_CAPACITY;
            let limits = TextLayoutLimits::EMBEDDED.with_cache_bytes(65_536);
            let buf = TextLayoutBuffer::WorkspaceGlyphs;
            let is_ws = matches!(buf, TextLayoutBuffer::WorkspaceGlyphs);
            let msg = format!(
                "{}|{}|{}|{}|{}|{}",
                cap.layout_slots,
                cap.glyphs,
                cap.workspace.runs,
                cap.workspace.scratch_glyphs,
                limits.cache_bytes,
                is_ws,
            );
            for (_e, mut text) in q {
                let _ = text.try_set_str(&msg);
            }
        }
    "#;

    let out = compiler()
        .compile_str(SRC)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.add_system(handle.system("report").unwrap());
    vm.step();

    let out_e = entity(&vm.world, "out");
    let text = vm.world.get::<mirui::ui::widgets::Text>(out_e).unwrap();
    assert_eq!(text.resolve(None).as_ref(), "33|384|16|32|65536|true");
}
