//! `Text` widgets in a typed `#[compose]`: the `Text` is inserted as the
//! native expansion inserts it (static text, a reserved capacity, a
//! paragraph) and a `$` text is formatted and applied on each change, into
//! the reserved storage when the widget has a capacity.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirui::ui::style::{StylePreset, StyleSheet};
use mirui::ui::widgets::Text;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::style::StylePreset;
    use mirui::ui::widgets::ParagraphStyle;

    const LABEL: StylePreset<Text> = style!(max_lines: 2, left: 4, text_color: Color::rgb(1, 2, 3));
    const PLAIN: StylePreset<Text> = style!(left: 9, max_lines: 1);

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
    pub fn ticker(m: model!(Meter)) -> Entity {
        ui! {
            Column {
                Text (text: $ m.n() % 1000, capacity: 8)
            }
        }
    }

    #[compose(export)]
    pub fn texts(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                Text ("hello")
                Text ("para", paragraph: ParagraphStyle::label())
                Text (capacity: 16, "reserved")
                Text (capacity: 8)
                Text (text: $ m.n(), capacity: 8)
                Text (text: $ m.n() * k)
                Text (text: $ if m.n() > 2 { "big" } else { "small" }, paragraph: ParagraphStyle::label())
                Text (text: $ m.n() * 4000, capacity: 4)
                Text ("styled", style: LABEL)
                Text (text: $ m.n() + k, style: $ if m.n() > 2 { LABEL } else { PLAIN })
                Text ("classy", class: "hero")
                Text (text: $ m.n() + k, class: $ if m.n() > 2 { "hero" } else { "card" })
            }
        }
    }
});

/// The text, paragraph, capacity and style of every widget under `root`,
/// depth first.
fn texts(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        let text = world.get::<Text>(entity).map(|t| {
            (
                t.resolve(None).into_owned(),
                format!("{:?}", t.paragraph()),
                t.capacity(),
            )
        });
        out.push(format!("{text:?} {:?}", world.get::<Style>(entity)));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn sheet() -> StyleSheet {
    StyleSheet::new()
        .class("hero", StylePreset::FILL)
        .class("card", mirui::style!(height: 12))
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap();
    assert!(
        module.view().unwrap().find_function("texts#text").is_some(),
        "the typed pipeline owns `texts`"
    );
    module
}

#[test]
fn texts_build_and_follow_like_native() {
    let module = typed_module();
    for k in [0, 7] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_systems();
        native.world.insert_resource(sheet());
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::texts(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_systems();
        vm.world.insert_resource(sheet());
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "texts", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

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
            let at = format!("{k} round {round}");
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "{at}"
            );
            let expected = texts(&native.world, native_root);
            assert_eq!(expected, texts(&vm.world, vm_root), "{at}");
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
    static FAIL_RESERVATION: Cell<Option<usize>> = const { Cell::new(None) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if FAIL_RESERVATION.with(|size| size.get() == Some(layout.size())) {
            FAIL_RESERVATION.set(None);
            return std::ptr::null_mut();
        }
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

/// A bounded `$` text formats into the VM's scoped string and commits it
/// into the reserved storage: 300 changes allocate nothing on either side
/// and leave the same text.
#[test]
fn bounded_text_bindings_allocate_nothing_like_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(80, 40);
    native.with_default_systems();
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::ticker(meter.clone()));
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "ticker", &[]).unwrap();
    vm.step();
    let slot = vm.module_model_slot(id, "Meter").unwrap();

    let mut bump_native = || {
        mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
    };
    let mut bump_vm = || {
        vm.call_model_method(id, slot, "bump", &[]).unwrap();
    };
    // Warm up: the first runs size the VM's scoped string storage.
    for _ in 0..4 {
        bump_native();
        bump_vm();
    }
    const FRAMES: usize = 300;
    let native_allocs = allocations(|| (0..FRAMES).for_each(|_| bump_native()));
    let vm_allocs = allocations(|| (0..FRAMES).for_each(|_| bump_vm()));
    assert_eq!(texts(&native.world, native_root), texts(&vm.world, vm_root));
    assert_eq!((vm_allocs, native_allocs), (0, 0));
}

#[test]
fn failed_widget_reservation_reports_the_requested_bytes_and_traps() {
    for widget in ["Text", "Button"] {
        let source = format!(
            r#"
            use mirui::prelude::*;
            #[compose(export)]
            fn panel() -> Entity {{
                ui! {{ Column {{
                    MirrorOf(id("later"),id:"mirror")
                    {widget} (capacity: 32749, "status")
                    View(id:"later")
                }} }}
            }}
        "#
        );
        let module = compile_with(&Compiler::new(), &source).unwrap();
        let mut app: Headless = App::headless(80, 40);
        let root = app.spawn_root().id();
        let id = app.load_module(&module).unwrap().id();
        // Reject exactly the empty label's reservation on this test thread.
        FAIL_RESERVATION.set(Some(32749));
        let result = VmRuntime::mount(&mut app.world, root, id, "panel", &[]);
        assert!(FAIL_RESERVATION.take().is_none());
        assert!(app.world.find_by_id("mirror").is_none());
        assert!(app.world.find_by_id("later").is_none());
        assert_eq!(app.world.query::<mirui::ui::Widget>().iter().count(), 1);
        let mirvm::VmError::Trap(info) = result.unwrap_err() else {
            panic!("expected a reservation trap");
        };
        assert_eq!(
            info.code,
            mirvm::TrapCode::User(mircc::codegen::ops::trap::UNWRAP_ERR)
        );
        let message = info.message.unwrap();
        assert!(message.as_str().contains(widget), "{message}");
        assert!(message.as_str().contains("32749"), "{message}");
        let mount = VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
        assert!(app.world.find_by_id("later").is_some());
        VmRuntime::unmount(&mut app.world, mount);
    }
}
