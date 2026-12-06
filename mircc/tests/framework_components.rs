//! Typed `#[system]` code over the framework's own components and
//! resources, described like any extension's: the same systems compiled
//! natively and for the VM leave the same world, and typed code reaches them
//! through described callables only.

use mircc::Compiler;
use mirui::anim::TransformState;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::input::event::focus::Focusable;
use mirui::types::Fixed;
use mirui::ui::state::UserState;
use mirui::ui::widgets::TransformOrigin;
use mirui::ui::{Hidden, HitTarget, OffscreenRender, Style};
use mirvm::runtime::{MirvmAppExt, VmRuntime};

mod support;
use support::Headless;

/// The native build of [`SOURCE`].
#[mirui::module]
mod native {
    use mirui::anim::{MotionPolicy, TransformState};
    use mirui::input::event::focus::{FocusState, Focusable};
    use mirui::prelude::*;
    use mirui::ui::layout::{FlexDirection, LayoutStyle};
    use mirui::ui::state::UserState;
    use mirui::ui::widgets::TransformOrigin;
    use mirui::ui::{ComputedRect, Hidden, HitTarget, OffscreenRender, Style, WidgetRoot};

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column (id: "root") {
                View (id: "a", width: 10, height: 6)
                View (id: "b", width: 12, height: 6)
                View (id: "c", width: 14, height: 6)
            }
        }
    }

    #[system(export)]
    pub fn grow(q: query!(mut Style; with HitTarget; without Hidden;)) {
        for s in q {
            s.layout = LayoutStyle {
                direction: FlexDirection::Row,
                grow: Fixed::ONE,
                height: s.layout.height,
                ..Default::default()
            };
            s.layout.width = Dimension::Px(Fixed::from_int(30));
            s.border_width += Fixed::ONE;
            s.clip_children = true;
        }
    }

    #[system(export)]
    pub fn spin(q: query!(mut TransformState), fx: query!(mut OffscreenRender)) {
        for t in q {
            t.rotate_deg += Fixed::from_int(15);
            t.tx += t.sx;
        }
        for o in fx {
            if o.opacity > 40 {
                o.opacity -= 40;
            }
        }
    }

    #[system(export)]
    pub fn measure(
        rects: query!(ComputedRect; with Focusable;),
        states: query!(UserState),
        focus: res!(FocusState),
        motion: res!(MotionPolicy),
        root: res!(WidgetRoot),
        out: query!(mut TransformOrigin),
    ) {
        let mut width = Fixed::ZERO;
        for r in rects {
            width += r.0.w;
        }
        let mut flags = 0;
        if focus.focused.is_none() {
            flags += 1;
        }
        if *motion == MotionPolicy::Normal {
            flags += 10;
        }
        for s in states {
            if *s == UserState::Disabled {
                flags += 100;
            }
        }
        let _ = root.0;
        for o in out {
            o.x = width;
            o.y = Fixed::from_int(flags);
        }
    }
}

/// The same systems for the VM.
const SOURCE: &str = r#"
    use mirui::anim::{MotionPolicy, TransformState};
    use mirui::input::event::focus::{FocusState, Focusable};
    use mirui::ui::layout::{FlexDirection, LayoutStyle};
    use mirui::ui::state::UserState;
    use mirui::ui::widgets::TransformOrigin;
    use mirui::ui::{ComputedRect, Hidden, HitTarget, OffscreenRender, Style, WidgetRoot};

    #[compose(export)]
    fn panel() -> Entity {
        ui! {
            Column (id: "root") {
                View (id: "a", width: 10, height: 6)
                View (id: "b", width: 12, height: 6)
                View (id: "c", width: 14, height: 6)
            }
        }
    }

    #[system(export)]
    fn grow(q: query!(mut Style; with HitTarget; without Hidden;)) {
        for s in q {
            s.layout = LayoutStyle {
                direction: FlexDirection::Row,
                grow: Fixed::ONE,
                height: s.layout.height,
                ..Default::default()
            };
            s.layout.width = Dimension::Px(Fixed::from_int(30));
            s.border_width += Fixed::ONE;
            s.clip_children = true;
        }
    }

    #[system(export)]
    fn spin(q: query!(mut TransformState), fx: query!(mut OffscreenRender)) {
        for t in q {
            t.rotate_deg += Fixed::from_int(15);
            t.tx += t.sx;
        }
        for o in fx {
            if o.opacity > 40 {
                o.opacity -= 40;
            }
        }
    }

    #[system(export)]
    fn measure(
        rects: query!(ComputedRect; with Focusable;),
        states: query!(UserState),
        focus: res!(FocusState),
        motion: res!(MotionPolicy),
        root: res!(WidgetRoot),
        out: query!(mut TransformOrigin),
    ) {
        let mut width = Fixed::ZERO;
        for r in rects {
            width += r.0.w;
        }
        let mut flags = 0;
        if focus.focused.is_none() {
            flags += 1;
        }
        if *motion == MotionPolicy::Normal {
            flags += 10;
        }
        for s in states {
            if *s == UserState::Disabled {
                flags += 100;
            }
        }
        let _ = root.0;
        for o in out {
            o.x = width;
            o.y = Fixed::from_int(flags);
        }
    }
"#;

const SYSTEMS: [&str; 3] = ["grow", "spin", "measure"];

fn entity(world: &World, id: &str) -> Entity {
    world.find_by_id(id).unwrap()
}

/// Put the framework components on the panel's entities.
fn seed(world: &mut World) {
    let (a, b, c) = (entity(world, "a"), entity(world, "b"), entity(world, "c"));
    world.insert(a, HitTarget);
    world.insert(b, HitTarget);
    world.insert(b, Hidden);
    world.insert(a, Focusable);
    world.insert(c, Focusable);
    world.insert(c, UserState::Disabled);
    world.insert(
        a,
        TransformState {
            sx: Fixed::from_int(2),
            ..TransformState::default()
        },
    );
    world.insert(c, OffscreenRender::default().with_opacity(200));
    let root = entity(world, "root");
    world.insert(root, TransformOrigin::CENTRE);
}

/// What the systems change, per entity.
fn state(world: &World) -> Vec<String> {
    let mut out = Vec::new();
    for id in ["a", "b", "c"] {
        let e = entity(world, id);
        let style = world.get::<Style>(e).unwrap();
        out.push(format!(
            "{id}: {:?} {:?} {} {:?} {:?}",
            style.layout,
            style.border_width,
            style.clip_children,
            world.get::<TransformState>(e),
            world.get::<OffscreenRender>(e).map(|o| o.opacity),
        ));
    }
    out.push(format!(
        "{:?}",
        world.get::<TransformOrigin>(entity(world, "root"))
    ));
    out
}

fn compiler() -> Compiler {
    Compiler::new().with_new_pipeline()
}

fn vm_app() -> (Headless, mirvm::ModuleHandle) {
    let out = compiler()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app: Headless = App::headless(64, 48);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).expect("load");
    VmRuntime::mount(&mut app.world, root, handle.id(), "panel", &[]).expect("mount");
    app.step();
    seed(&mut app.world);
    for name in SYSTEMS {
        app.add_system(handle.system(name).unwrap());
    }
    (app, handle)
}

#[test]
fn framework_components_and_resources_match_native() {
    let mut native: Headless = App::headless(64, 48);
    native.with_default_widgets();
    let root = native.spawn_root().id();
    native.compose(root, native::panel());
    native.step();
    seed(&mut native.world);
    native.add_system(native::grow::system());
    native.add_system(native::spin::system());
    native.add_system(native::measure::system());

    let (mut vm, _) = vm_app();
    for frame in 0..3 {
        native.step();
        vm.step();
        assert_eq!(state(&native.world), state(&vm.world), "frame {frame}");
    }
    let origin = *vm
        .world
        .get::<TransformOrigin>(entity(&vm.world, "root"))
        .unwrap();
    let a = vm
        .world
        .get::<Style>(entity(&vm.world, "a"))
        .unwrap()
        .layout;
    assert_eq!(a.direction, mirui::ui::layout::FlexDirection::Row);
    assert_eq!(a.grow, Fixed::ONE);
    assert_eq!(a.height, mirui::types::Dimension::px(6));
    // a is 30 wide after `grow`, c keeps 14; unfocused, normal motion, c disabled.
    assert_eq!(origin.x, Fixed::from_int(44));
    assert_eq!(origin.y, Fixed::from_int(111));
}

/// Typed code reaches framework components through their described
/// callables: no built-in component or resource operation, and no query
/// operand in the built-in range.
#[test]
fn typed_code_uses_no_builtin_ecs_operations() {
    use mirui_schema::ecs::{BUILTIN_COMP_BIT, NATIVE_COMP_BIT};
    use mirvm::format::{Inst, Op, VerifyLimits, verify_module};
    let out = compiler()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let view = verify_module(&out.mrvm_bytes, &VerifyLimits::default()).unwrap();
    let mut operands = 0;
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
            if matches!(
                inst.op,
                Op::QueryOpen | Op::QueryWith | Op::QueryWithout | Op::HasComponent
            ) {
                assert!(
                    inst.imm & BUILTIN_COMP_BIT == 0 && inst.imm & NATIVE_COMP_BIT != 0,
                    "{:x}",
                    inst.imm
                );
                operands += 1;
            }
        }
    }
    assert_eq!(operands, 9);
}

/// Many frames of the query systems allocate nothing and leave the VM's
/// native handles where they were.
#[test]
fn framework_query_systems_stay_flat() {
    let (mut vm, _) = vm_app();
    for _ in 0..4 {
        vm.systems.run_all(&mut vm.world).unwrap();
    }
    let handles = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .native_handle_counts();
    let allocs = count_allocs(|| {
        for _ in 0..300 {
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
}

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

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
