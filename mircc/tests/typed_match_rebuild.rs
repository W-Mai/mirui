//! A `$ match` whose patterns bind, in a typed `#[compose]`: the arm the
//! model selects is built anew from each value, as the native expansion
//! rebuilds it, keeps its place among its siblings, and retiring the
//! previous arm keeps no more memory than the native expansion does.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock, World};
use mirui::types::Fixed;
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

        pub fn add(&mut self, k: i32) {
            self.n += k;
        }
    }

    #[compose(export)]
    pub fn tapping(m: model!(Meter)) -> Entity {
        ui! {
            Column (width: 80, height: 40) {
                match $ m.n() % 4 {
                    0 => {
                        View (width: 80, height: 40) on Tap { m.add(3); }
                    }
                    n => {
                        Spacer on Tap { m.add(n * 10); }
                    }
                }
            }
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
    #[derive(Clone, Copy)]
    pub enum Kind {
        A(i32),
        B(i32),
        C,
    }

    #[compose(export)]
    #[allow(unused_parens)]
    pub fn block_and_or_match(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                match $ (if m.n() % 3 == 0 {
                    Kind::A(m.n() + k)
                } else if m.n() % 3 == 1 {
                    Kind::B(m.n() + k * 2)
                } else {
                    Kind::C
                }) {
                    Kind::A(n) | Kind::B(n) => {
                        Spacer (width: n)
                    }
                    Kind::C => {
                        Row
                    }
                }
                match ({
                    let base = k;
                    if base > 0 { Kind::A(base) } else { Kind::B(-base) }
                }) {
                    Kind::A(v) | Kind::B(v) => {
                        Spacer (width: v)
                    }
                    Kind::C => {
                        View
                    }
                }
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
        native.with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::rebinding(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_systems();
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
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap();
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

/// The centre of the widget the `match` built under `root`'s column.
fn arm_centre(app: &Headless, root: Entity) -> (Fixed, Fixed) {
    let column = app.world.get::<Children>(root).unwrap().0[0];
    let target = app.world.get::<Children>(column).unwrap().0[0];
    let rect = app.world.get::<mirui::ui::ComputedRect>(target).unwrap().0;
    assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO, "{rect:?}");
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

/// A tap at (`x`, `y`) at `now_ms`, as a host dispatches it.
fn tap(app: &mut Headless, root: Entity, now_ms: u32, x: Fixed, y: Fixed) {
    use mirui::input::event::input::{InputEvent, PointerKind};
    let kind = PointerKind::Mouse;
    for (at, event) in [
        (
            now_ms,
            InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            },
        ),
        (
            now_ms + 50,
            InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            },
        ),
    ] {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(u64::from(at) * 1_000_000);
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &event, at, 80, 40);
        mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    }
    app.step();
}

/// The arm's own handler changes the scrutinee: each tap retires the arm
/// it reached and builds the one the new value selects, with its binding.
#[test]
fn a_tap_in_a_bound_arm_rebuilds_it_like_native() {
    let module = typed_module();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("tapping#select")
            .is_some()
    );
    let mut native: Headless = App::headless(80, 40);
    native.with_default_systems();
    native.add_resource(MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::tapping(meter.clone()));
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_systems();
    vm.add_resource(MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "tapping", &[]).unwrap();
    vm.step();
    let slot = vm.module_model_slot(id, "Meter").unwrap();

    let mut seen = Vec::new();
    for round in 1..=6u32 {
        let (x, y) = arm_centre(&native, native_root);
        assert_eq!((x, y), arm_centre(&vm, vm_root), "round {round}");
        tap(&mut native, native_root, round * 1000, x, y);
        tap(&mut vm, vm_root, round * 1000, x, y);
        vm.step();
        native.step();
        let n = mirui::__macro_support::with_world_scope(&mut native.world, || meter.n());
        let vm_n = VmRuntime::read_model_field_named(&vm.world, slot, "n").unwrap();
        assert_eq!(vm_n.data as i32, n, "round {round}");
        seen.push(n);
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "round {round}"
        );
        assert_eq!(
            transforms(&native.world, native_root),
            transforms(&vm.world, vm_root),
            "round {round}"
        );
    }
    // n = 1 → 11 (n % 4 = 3) → 41 (1) → 51 (3) → 81 (1) → 91 (3) → 121.
    assert_eq!(seen, [11, 41, 51, 81, 91, 121]);
}

/// Regression test for block scrutinees and or-patterns with bindings in `ui!`.
#[test]
fn block_scrutinee_and_or_pattern_match_in_ui_matches_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(200, 100);
    native.with_default_systems();
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::block_and_or_match(meter.clone(), 4));
    native.step();

    let mut vm: Headless = App::headless(200, 100);
    vm.with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(
        &mut vm.world,
        vm_root,
        id,
        "block_and_or_match",
        &[Val::i32(4)],
    )
    .unwrap();
    vm.step();
    let slot = vm.module_model_slot(id, "Meter").unwrap();

    for round in 0..6 {
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "round {round}"
        );
        mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
        native.step();
        vm.call_model_method(id, slot, "bump", &[]).unwrap();
        vm.step();
    }
}
