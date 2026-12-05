//! A `$ match` whose patterns bind, in a typed `#[compose]`: the arm the
//! model selects is built anew from each value, as the native expansion
//! rebuilds it, keeps its place among its siblings, and retiring the
//! previous arm keeps no more memory than the native expansion does.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::transform::Transform;
use mirui::ui::Children;
use mirui::ui::widgets::WidgetTransform;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::types::transform::Transform;

    #[model]
    pub struct Meter {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Meter {
        pub fn new() -> Self {
            Self { n: 1 }
        }

        pub fn bump(&mut self) {
            self.n += 2;
        }
    }

    #[compose(export)]
    pub fn rebinding(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                View
                match $ (m.n() % 3, m.n() > 4) {
                    (0, _) => {
                        Row
                    }
                    (r, true) => {
                        View (transform: $ Transform::translate(Fixed::from_int(m.n() + r + k), Fixed::ZERO))
                        Spacer (width: r)
                    }
                    (r, false) => {
                        Row {
                            Spacer (width: r + k)
                        }
                    }
                }
                Stack
            }
        }
    }
});

/// Counts the live bytes of the measuring thread (tests run in parallel).
struct CountingAlloc;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

fn note(delta: isize) {
    if TRACK.with(Cell::get) {
        LIVE.with(|n| n.set(n.get() + delta));
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

/// The bytes `f` leaves allocated on this thread.
fn retained(f: impl FnOnce()) -> isize {
    LIVE.with(|n| n.set(0));
    TRACK.with(|t| t.set(true));
    f();
    TRACK.with(|t| t.set(false));
    LIVE.with(Cell::get)
}

/// The transform props put on every widget under `root`, depth first.
fn transforms(world: &World, root: Entity) -> Vec<Option<Transform>> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(world.get::<WidgetTransform>(entity).map(|t| t.0));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

/// The tree of both backends, mounted with `k`, and a bump of each meter.
struct Apps {
    native: Headless,
    native_root: Entity,
    meter: <module::Meter as mirui::core::model::Model>::Handle,
    vm: Headless,
    vm_root: Entity,
    id: mirvm::ModuleId,
    slot: mirvm::ModelSlotId,
}

impl Apps {
    fn new(module: &Module, k: i32) -> Self {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::rebinding(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "rebinding", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();
        Apps {
            native,
            native_root,
            meter,
            vm,
            vm_root,
            id,
            slot,
        }
    }

    fn bump_native(&mut self) {
        let meter = self.meter.clone();
        mirui::__macro_support::with_world_scope(&mut self.native.world, || meter.bump());
        for _ in 0..2 {
            self.native.step();
        }
    }

    fn bump_vm(&mut self) {
        self.vm
            .call_model_method(self.id, self.slot, "bump", &[])
            .unwrap();
        for _ in 0..2 {
            self.vm.step();
        }
    }
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("rebinding#select")
            .is_some(),
        "the typed pipeline owns `rebinding`"
    );
    module
}

#[test]
fn bound_arms_rebuild_like_native() {
    let module = typed_module();
    for k in [0, 4] {
        let mut apps = Apps::new(&module, k);
        // n = 1, 3, 5, 7, 9, 11, 13: arms (1, false), (0, _), (2, true),
        // (1, true), (0, _), (2, true), (1, true): the bound arm changes its
        // binding while it stays selected.
        for round in 0..7 {
            if round > 0 {
                apps.bump_native();
                apps.bump_vm();
            } else {
                apps.native.step();
                apps.vm.step();
            }
            let at = format!("{k} round {round}");
            assert_eq!(
                dump_tree(&apps.native.world, apps.native_root),
                dump_tree(&apps.vm.world, apps.vm_root),
                "{at}"
            );
            assert_eq!(
                transforms(&apps.native.world, apps.native_root),
                transforms(&apps.vm.world, apps.vm_root),
                "{at}"
            );
        }
    }
}

#[test]
fn many_rebuilds_retain_no_more_than_native() {
    let module = typed_module();
    let mut apps = Apps::new(&module, 2);
    apps.native.step();
    apps.vm.step();
    // Let pools and caches reach their working size first.
    for _ in 0..30 {
        apps.bump_native();
        apps.bump_vm();
    }
    const CHANGES: usize = 300;
    let native = retained(|| (0..CHANGES).for_each(|_| apps.bump_native()));
    let vm = retained(|| (0..CHANGES).for_each(|_| apps.bump_vm()));
    // One more bucket of a growing table is allowed either way.
    let slack = 64 * 1024;
    assert!(
        vm <= native.max(0) + slack,
        "{CHANGES} rebuilds retain {vm} bytes under the VM, {native} natively"
    );
}
