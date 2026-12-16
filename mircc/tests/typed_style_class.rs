//! `style:` presets and `class:` lists of layout widgets in a typed
//! `#[compose]` (a common preset on a `Button` or `Text` too, as its
//! generic native impl allows): the preset applies before the widget is attached, the
//! class list after over the fields written so far, and a `class: $ ..`
//! binding replaces the list on each change, as the native expansion does.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirui::ui::style::{StylePreset, StyleSheet};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::style::StylePreset;

    const CARD: StylePreset = style!(width: 30, bg_color: Color::rgb(1, 2, 3));
    const WIDE: StylePreset = style!(width: 50, height: 8);
    const TALL: StylePreset = style!(height: 20, bg_color: Color::rgb(7, 8, 9));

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
    pub fn styled(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column () {
                View (style: CARD)
                View (style: CARD, height: 5, class: "hero")
                Row (class: "hero card", width: k)
                View (height: 4, class: $if m.n() > 2 { "hero" } else { "card" })
                Stack (style: CARD, class: $if m.n() > 4 { "card" } else { "hero card" })
                Button (style: TALL, "go")
                Text (style: CARD, "label")
                View (class: ["card", "hero"])
                View (width: 3, class: &["hero"])
            }
        }
    }

    #[compose(export)]
    pub fn alternating(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column () {
                View (width: k, style: $if m.n() % 4 == 1 { WIDE } else { TALL })
            }
        }
    }

    #[compose(export)]
    pub fn classy(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column () {
                View (width: k, class: $if m.n() % 4 == 1 { "hero" } else { "card" })
            }
        }
    }

    /// `style: $` bindings: alone, beside an authored field and a static
    /// class list, beside a class binding and beside a static class list
    /// whose fields the binding releases; a static preset beside a class
    /// binding.
    #[compose(export)]
    pub fn restyled(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column () {
                View (style: $if m.n() > 2 { WIDE } else { TALL })
                View (width: k, style: $if m.n() > 4 { TALL } else { WIDE }, class: "card")
                Row (
                    style: $if m.n() % 4 == 1 { CARD } else { TALL },
                    class: $if m.n() > 2 { "hero" } else { "card" }
                )
                Row (style: $if m.n() % 4 == 1 { CARD } else { TALL }, class: "hero")
                Row (style: TALL, class: $if m.n() > 2 { "hero" } else { "card" })
                Button (style: $if m.n() > 2 { WIDE } else { TALL }, "go")
                Text (style: $if m.n() > 4 { TALL } else { CARD }, "label")
            }
        }
    }
});

/// The `Style` of every widget under `root`, depth first.
fn styles(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(format!("{:?}", world.get::<Style>(entity)));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn sheet() -> StyleSheet {
    StyleSheet::new().class("hero", StylePreset::FILL).class(
        "card",
        mirui::style!(height: 12, bg_color: mirui::types::Color::rgb(4, 5, 6)),
    )
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap();
    let view = module.view().unwrap();
    for typed in ["styled#class", "restyled#style"] {
        assert!(view.find_function(typed).is_some(), "{typed}");
    }
    module
}

#[test]
fn presets_and_classes_apply_like_native() {
    runs_like_native("styled", module::styled);
}

#[test]
fn style_bindings_apply_like_native() {
    runs_like_native("restyled", module::restyled);
}

/// Mounts `name` with `k` on both sides and compares every widget's
/// `Style` over three values of the meter.
fn runs_like_native<F, R>(
    name: &str,
    compose: impl Fn(<module::Meter as mirui::core::model::Model>::Handle, i32) -> F,
) where
    F: FnOnce(&mut mirui::ui::UiScope<'_>) -> R,
{
    let module = typed_module();
    for k in [0, 9] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_systems();
        native.world.insert_resource(sheet());
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, compose(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_systems();
        vm.world.insert_resource(sheet());
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, name, &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        // n = 1, 3, 5: the bindings change their lists in turn.
        let mut seen = Vec::new();
        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
            }
            for _ in 0..2 {
                native.step();
                vm.step();
            }
            let at = format!("{name} {k} round {round}");
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "{at}"
            );
            let expected = styles(&native.world, native_root);
            assert_eq!(expected, styles(&vm.world, vm_root), "{at}");
            seen.push(expected);
        }
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
    }
}

/// Counts the allocations of the measuring thread (tests run in parallel).
struct CountingAlloc;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.with(Cell::get) {
            COUNT.with(|n| n.set(n.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

/// The allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|n| n.set(0));
    TRACK.with(|t| t.set(true));
    f();
    TRACK.with(|t| t.set(false));
    COUNT.with(Cell::get)
}

/// A class binding naming module string literals changes its list without
/// allocating more than the native binding: both borrow the names.
#[test]
fn class_binding_changes_allocate_like_native() {
    compare_allocations("classy", module::classy);
}

#[test]
fn changing_between_style_constants_allocates_like_native_after_warmup() {
    runs_like_native("alternating", module::alternating);
    compare_allocations("alternating", module::alternating);
}

fn compare_allocations<F, R>(
    name: &str,
    compose: impl Fn(<module::Meter as mirui::core::model::Model>::Handle, i32) -> F,
) where
    F: FnOnce(&mut mirui::ui::UiScope<'_>) -> R,
{
    let module = typed_module();
    let mut native: Headless = App::headless(80, 40);
    native.with_default_systems();
    native.world.insert_resource(sheet());
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, compose(meter.clone(), 3));

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_systems();
    vm.world.insert_resource(sheet());
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, name, &[Val::i32(3)]).unwrap();
    let slot = vm.module_model_slot(id, "Meter").unwrap();

    let mut bump_native = || {
        mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
        native.step();
    };
    let mut bump_vm = || {
        vm.call_model_method(id, slot, "bump", &[]).unwrap();
        vm.step();
    };
    for _ in 0..30 {
        bump_native();
        bump_vm();
    }
    const CHANGES: usize = 200;
    let native = allocations(|| (0..CHANGES).for_each(|_| bump_native()));
    let vm = allocations(|| (0..CHANGES).for_each(|_| bump_vm()));
    assert!(
        vm <= native,
        "{CHANGES} changes to {name} allocate {vm} times under the VM, {native} natively"
    );
}

#[test]
fn reloading_rebuilds_the_selected_style_constant() {
    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_systems();
    let root = vm.spawn_root().id();
    let id = vm.load_module(&typed_module()).unwrap().id();
    VmRuntime::mount(&mut vm.world, root, id, "alternating", &[Val::i32(3)]).unwrap();
    vm.step();
    let before = styles(&vm.world, root);
    let changed = compile_with(
        &Compiler::new(),
        &module::SOURCE
            .replace("height: 8", "height: 18")
            .replace("height : 8", "height : 18"),
    )
    .unwrap();
    VmRuntime::reload_module(&mut vm.world, id, &changed).unwrap();
    vm.step();
    let after = styles(&vm.world, root);
    assert_eq!(before.len(), after.len());
    assert_ne!(before, after);
}
