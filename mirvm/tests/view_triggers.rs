#![cfg(feature = "std")]
//! Trigger parity between VM module views and native `#[view]`s:
//! - (a) reading a model field (required & optional handles, unwatched fields,
//!   no-op writes, handle rebinding, zero-alloc steady state, reload & unload);
//! - (b) reading another entity via a query (cross-entity `HasComponent` +
//!   field load, query iteration `QueryOpen`/`QueryNext`, local-only
//!   `QueryScope` isolation, native/described component `NATIVE_COMP_BIT`
//!   dependency & unlinked rejection, zero-alloc steady state, reload & unload).

#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mirui::api::{CallableRef, NativeAbi, NativeApi};
use mirui::app::App;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::render::command::DrawCommand;
use mirui::surface::FramebufferAccess;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Fixed, PhysicalRect};
use mirui::ui::view::PaintCtx;
use mirui::ui::{PaintPhaseHosts, ViewRegistry};
use mirui_schema::ecs::NATIVE_COMP_BIT;
use mirvm::error::VmError;
use mirvm::format::{
    CapabilityMask, ComponentFieldSchema, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema,
    ModuleBuilder, Op, ViewModelWatch, ViewSchema,
};
use mirvm::native::{NativeCx, NativeThunk, Trap, VmAbi};
use mirvm::runtime::{ModuleId, VmComponentInstance, VmComponentKeys, VmRuntime};
use mirvm::val::{Val, ValTag};
use mirvm::{Module, VmPaintHost};
use tracking_allocator::tracked_allocations;

type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

thread_local! {
    static FLUSHED: Cell<bool> = const { Cell::new(false) };
    static PAINTED_X: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

fn on_flush(_: &[u8], _: PhysicalRect) {
    FLUSHED.with(|f| f.set(true));
}

fn new_app() -> TestApp {
    let flush: fn(&[u8], PhysicalRect) = on_flush;
    App::new(FramebufSurface::new(48, 48, flush))
}

fn repaints(app: &mut TestApp) -> bool {
    FLUSHED.with(|f| f.set(false));
    app.render_dirty().expect("render_dirty");
    FLUSHED.with(Cell::take)
}

fn take_painted_x() -> Vec<i32> {
    PAINTED_X.with(|xs| core::mem::take(&mut *xs.borrow_mut()))
}

fn framebuffer(app: &mut TestApp) -> Vec<u8> {
    app.backend
        .framebuffer()
        .read_pixels()
        .expect("read_pixels")
        .bytes()
        .to_vec()
}

fn plain_field(name_str_idx: u16) -> ComponentFieldSchema {
    ComponentFieldSchema {
        name_str_idx,
        ty_tag: ValTag::Unit as u8,
        default_val: Val::UNIT,
        enum_hash: 0,
    }
}

/// Shared drawing routine used by both native `#[view]`s and the VM paint
/// thunk so pixel comparisons verify the actual drawn values.
fn fill_level(ctx: &mut PaintCtx<'_>, level: i32) {
    let r = ((level * 37) & 0xff) as u8;
    let g = ((40 + level * 29) & 0xff) as u8;
    let b = ((220 - level * 23) & 0xff) as u8;
    ctx.draw(&DrawCommand::Fill {
        area: ctx.rect(),
        transform: ctx.transform(),
        quad: None,
        color: Color::rgb(r, g, b),
        radius: Fixed::ZERO,
        opa: 255,
    });
}

fn fill_level_logged(ctx: &mut PaintCtx<'_>, level: i32) {
    PAINTED_X.with(|xs| xs.borrow_mut().push(ctx.rect().x.to_int()));
    fill_level(ctx, level);
}

fn fill_alt(ctx: &mut PaintCtx<'_>, level: i32) {
    let r = ((250 - level * 19) & 0xff) as u8;
    let g = ((180 - level * 17) & 0xff) as u8;
    let b = ((30 + level * 41) & 0xff) as u8;
    ctx.draw(&DrawCommand::Fill {
        area: ctx.rect(),
        transform: ctx.transform(),
        quad: None,
        color: Color::rgb(r, g, b),
        radius: Fixed::ZERO,
        opa: 255,
    });
}

mod paint_ext {
    use mirui::native;

    #[native]
    pub fn draw_level(_paint_handle: u32, _level: i32) {}

    #[native]
    pub fn draw_alt(_paint_handle: u32, _level: i32) {}

    #[native]
    pub fn draw_logged(_paint_handle: u32, _level: i32) {}

    mirui::native_manifest! {
        pub TestPaint;
        namespace = "test_paint";
        version = 1;
        fns: [draw_level, draw_alt, draw_logged];
    }
}

fn thunk_draw_level(cx: &mut NativeCx<'_>, args: &[Val], _out: &mut [Val]) -> Result<(), Trap> {
    if args.len() != 2 {
        return Err(Trap::SlotCount {
            expected: 2,
            got: args.len() as u16,
        });
    }
    let level = args[1].as_i32().map_err(|_| Trap::BadSlot { index: 1 })?;
    VmAbi::with_paint(cx, args[0], |ctx| fill_level(ctx, level))
}

fn thunk_draw_alt(cx: &mut NativeCx<'_>, args: &[Val], _out: &mut [Val]) -> Result<(), Trap> {
    if args.len() != 2 {
        return Err(Trap::SlotCount {
            expected: 2,
            got: args.len() as u16,
        });
    }
    let level = args[1].as_i32().map_err(|_| Trap::BadSlot { index: 1 })?;
    VmAbi::with_paint(cx, args[0], |ctx| fill_alt(ctx, level))
}

fn thunk_draw_logged(cx: &mut NativeCx<'_>, args: &[Val], _out: &mut [Val]) -> Result<(), Trap> {
    if args.len() != 2 {
        return Err(Trap::SlotCount {
            expected: 2,
            got: args.len() as u16,
        });
    }
    let level = args[1].as_i32().map_err(|_| Trap::BadSlot { index: 1 })?;
    VmAbi::with_paint(cx, args[0], |ctx| fill_level_logged(ctx, level))
}

fn test_paint_id(name: &str) -> u16 {
    paint_ext::TestPaint::description()
        .callables()
        .find_map(|(id, callable)| match callable {
            CallableRef::Fn { item, .. } if item.name == name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("callable {name}"))
}

fn install_vm_with_test_paint(app: &mut TestApp) {
    let mut rt = VmRuntime::new();
    let desc = paint_ext::TestPaint::description();
    let mut thunks: Vec<NativeThunk> = paint_ext::TestPaint::thunks::<VmAbi>().to_vec();
    thunks[usize::from(test_paint_id("draw_level"))] = thunk_draw_level;
    thunks[usize::from(test_paint_id("draw_alt"))] = thunk_draw_alt;
    thunks[usize::from(test_paint_id("draw_logged"))] = thunk_draw_logged;
    rt.registry
        .register_native_parts(desc, thunks)
        .expect("register test_paint");
    app.world.insert_resource(rt);
    PaintPhaseHosts::install::<VmPaintHost>(&mut app.world);
}

fn mirui_style_query_and_border_width() -> (u16, u16) {
    let desc = mirui::api::Mirui::description();
    let query_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::ComponentQuery(comp) if comp.name == "Style" => Some(id),
            _ => None,
        })
        .expect("Style ComponentQuery");
    let field_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::ComponentField {
                component,
                field,
                write: false,
            } if component.name == "Style" && field.name == "border_width" => Some(id),
            _ => None,
        })
        .expect("Style.border_width read");
    (query_id, field_id)
}

fn style_box(w: i32, h: i32) -> Style {
    let mut style = Style::default();
    style.layout.width = Dimension::px(w);
    style.layout.height = Dimension::px(h);
    style
}

fn dyn_key(app: &TestApp, module: ModuleId, type_id: u16) -> mirui::ecs::DynComponentId {
    app.world
        .resource::<VmComponentKeys>()
        .expect("keys")
        .key(module, type_id)
        .expect("key")
}

// ---------------------------------------------------------------------------
// Native reference declarations for (a) model parity
// ---------------------------------------------------------------------------

#[mirui::model]
struct NativeCounter {
    #[observe]
    value: i32,
    #[observe]
    unrelated: i32,
}

#[mirui::model]
impl NativeCounter {
    fn set_value(&mut self, value: i32) {
        self.value = value;
    }

    fn set_unrelated(&mut self, unrelated: i32) {
        self.unrelated = unrelated;
    }
}

#[mirui::component]
struct NativeMeter {
    counter: model!(NativeCounter),
}

#[mirui::view(component = NativeMeter, priority = 70)]
fn native_meter(counter: model!(component.counter, watch(value)), paint: paint!()) {
    fill_level(paint, counter.value);
}

#[mirui::component]
struct NativeOptionalMeter {
    counter: model!(optional NativeCounter),
}

#[mirui::view(component = NativeOptionalMeter, priority = 70)]
fn native_optional_meter(
    counter: model!(optional component.counter, watch(value)),
    paint: paint!(),
) {
    fill_level(paint, counter.map_or(0, |c| c.value));
}

/// Build a module whose `Meter` component holds a `model!(Counter)` handle in
/// slot 0 and whose view watches `Counter.value` (field 0, NOT `unrelated`
/// field 1).
fn build_model_view_module(alt_paint: bool) -> Vec<u8> {
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::ECS_SYSTEMS),
    );
    let tp_desc = paint_ext::TestPaint::description();
    let tp_dep = b.add_native_dependency(tp_desc.namespace, tp_desc.version, tp_desc.fingerprint);
    let draw_fn = if alt_paint { "draw_alt" } else { "draw_level" };
    let draw_imp = b.add_native_import(tp_dep, test_paint_id(draw_fn), 2, 0);

    let counter = b.add_model(
        "Counter",
        true,
        &[
            ("value", ModelFieldSchema::FLAG_OBSERVED, Val::i32(1)),
            ("unrelated", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0)),
        ],
    );
    let field_name = b.add_str("counter");
    let meter = b.add_component("Meter", vec![plain_field(field_name)]);

    b.add_function_slots(
        "set_value",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 1,
            ret_slots: 0,
            local_slots: 1,
            max_stack: 4,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    b.add_function_slots(
        "set_unrelated",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 1,
            ret_slots: 0,
            local_slots: 1,
            max_stack: 4,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::ModelStoreField, 0, 1),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    // Paint function: fn(ctx: &mut PaintCtx, entity: Entity)
    // local 0 = ctx ref, local 1 = entity, local 2 = counter handle
    let paint = b.add_function_slots(
        "paint_meter",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 3,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::LocalCompLoadField, 0, meter),
            Inst::new(Op::StoreLocal, 2, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::ModelRef, 0x80 | 2, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::NativeCall, 0, draw_imp),
            Inst::op(Op::Ret),
        ],
    );

    let view_name = b.add_str("MeterView");
    b.add_view(ViewSchema {
        name_str_idx: view_name,
        component: meter,
        fn_idx: paint,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: Vec::new(),
        watches: vec![ViewModelWatch {
            flags: 0,
            source: 0,
            model: counter,
            field: 0,
        }],
    });

    b.encode()
}

#[test]
fn view_reading_model_field_matches_native_triggers_and_pixels() {
    let mut native = new_app();
    native.with_widget(native_meter::view());
    let native_counter = native
        .add_model(NativeCounter {
            value: 1,
            unrelated: 0,
        })
        .finish();
    let native_root = native.spawn_root().id();
    let native_entity = native.compose(native_root, |tree| tree.spawn(style_box(32, 32)));
    native.world.insert(
        native_entity,
        NativeMeter {
            counter: native_counter.clone(),
        },
    );

    let mut vm = new_app();
    install_vm_with_test_paint(&mut vm);
    let vm_root = vm.spawn_root().id();
    let vm_entity = vm.compose(vm_root, |tree| tree.spawn(style_box(32, 32)));
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(build_model_view_module(false)))
        .expect("load model view module");
    let slot_id = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(mod_id, "Counter")
        .unwrap();
    let counter_handle = Val::handle(mirvm::val::HandleKind::ModelSlot, slot_id.0);
    let meter_key = dyn_key(&vm, mod_id, 0);
    assert!(vm.world.insert_dynamic(
        vm_entity,
        meter_key,
        VmComponentInstance {
            module_id: mod_id,
            type_id: 0,
            fields: mirvm::runtime::VmFieldStorage::Inline {
                fields: [counter_handle, Val::UNIT, Val::UNIT, Val::UNIT],
                len: 1,
            },
        },
    ));

    // Frame 0: initial paint — both repaint and produce identical pixels.
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    let frame0 = framebuffer(&mut native);
    assert_eq!(framebuffer(&mut vm), frame0, "initial pixels match native");

    // Frame 1: idle — neither repaints.
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    // Frame 2: unwatched field `unrelated` changes — neither repaints!
    native_counter.set_unrelated(99);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_unrelated", &[Val::i32(99)]).unwrap();
    assert!(!repaints(&mut native), "native ignores unwatched field");
    assert!(!repaints(&mut vm), "vm ignores unwatched field");

    // Frame 3: watched field written with SAME value — neither repaints!
    native_counter.set_value(1);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_value", &[Val::i32(1)]).unwrap();
    assert!(!repaints(&mut native), "native ignores no-op write");
    assert!(!repaints(&mut vm), "vm ignores no-op write");

    // Frame 4: watched field changes to a new value — BOTH repaint on this
    // exact frame and pixels match byte-for-byte!
    native_counter.set_value(5);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_value", &[Val::i32(5)]).unwrap();
    assert!(repaints(&mut native), "native repaints on watched field");
    assert!(repaints(&mut vm), "vm repaints on watched field");
    let frame4 = framebuffer(&mut native);
    assert_ne!(frame4, frame0, "new value changed pixels");
    assert_eq!(framebuffer(&mut vm), frame4, "updated pixels match native");

    // Frame 5: settled again — neither repaints.
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    // Frame 6: steady-state model change + repaint allocates 0 bytes!
    let allocs = tracked_allocations(|| {
        VmRuntime::call_named(&mut vm.world, mod_id, "set_value", &[Val::i32(6)]).unwrap();
        assert!(repaints(&mut vm));
    });
    assert_eq!(
        allocs, 0,
        "steady-state model-triggered paint must not allocate"
    );
    native_counter.set_value(6);
    assert!(repaints(&mut native));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    // Hot reload with alternate painter: preserves Counter.value (6), rebinds
    // watches, and repaints with the new painter on both reload and later edits.
    let reloaded_mod = Module::from_mrvm(build_model_view_module(true)).expect("verify");
    VmRuntime::reload_module(&mut vm.world, mod_id, &reloaded_mod).expect("reload");
    assert!(repaints(&mut vm), "reload invalidates and repaints");
    let reloaded = framebuffer(&mut vm);
    assert_ne!(
        reloaded,
        framebuffer(&mut native),
        "alt painter drew different color"
    );
    assert!(!repaints(&mut vm));
    VmRuntime::call_named(&mut vm.world, mod_id, "set_value", &[Val::i32(7)]).unwrap();
    assert!(
        repaints(&mut vm),
        "reloaded view still observes model field"
    );
    assert_ne!(framebuffer(&mut vm), reloaded);

    // Unload tears down view + bindings: model edits no longer repaint.
    let before_unload = vm.world.resource::<ViewRegistry>().unwrap().len();
    assert!(VmRuntime::unload(&mut vm.world, mod_id));
    assert_eq!(
        vm.world.resource::<ViewRegistry>().unwrap().len(),
        before_unload - 1
    );
    assert!(repaints(&mut vm));
    assert!(!repaints(&mut vm));
}

#[test]
fn view_watching_optional_model_rebinds_and_unloads_like_native() {
    let mut native = new_app();
    native.with_widget(native_optional_meter::view());
    let nc1 = native
        .add_model(NativeCounter {
            value: 2,
            unrelated: 0,
        })
        .finish();
    let nc2 = native
        .add_model(NativeCounter {
            value: 9,
            unrelated: 0,
        })
        .finish();
    let nroot = native.spawn_root().id();
    let ne = native.compose(nroot, |tree| tree.spawn(style_box(32, 32)));
    native
        .world
        .insert(ne, NativeOptionalMeter { counter: None });

    let tp_desc = paint_ext::TestPaint::description();
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::ECS_SYSTEMS),
    );
    let tp_dep = b.add_native_dependency(tp_desc.namespace, tp_desc.version, tp_desc.fingerprint);
    let draw_imp = b.add_native_import(tp_dep, test_paint_id("draw_level"), 2, 0);
    let c0 = b.add_const(Val::i32(0));
    let u1 = b.add_const(Val::u32(1));
    let ca = b.add_model(
        "CounterA",
        true,
        &[("value", ModelFieldSchema::FLAG_OBSERVED, Val::i32(2))],
    );
    let _cb = b.add_model(
        "CounterB",
        true,
        &[("value", ModelFieldSchema::FLAG_OBSERVED, Val::i32(9))],
    );
    let f0 = b.add_str("counter_tag");
    let f1 = b.add_str("counter_handle");
    let opt_meter = b.add_component("OptMeter", vec![plain_field(f0), plain_field(f1)]);
    for (name, selector) in [("set_a", 0u8), ("set_b", 1u8)] {
        b.add_function_slots(
            name,
            FunctionFlags::NONE,
            FunctionSlots {
                param_slots: 1,
                ret_slots: 0,
                local_slots: 1,
                max_stack: 4,
            },
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::ModelStoreField, selector, 0),
                Inst::new(Op::ModelCommit, selector, 0),
                Inst::op(Op::Ret),
            ],
        );
    }
    let paint = b.add_function_slots(
        "paint_opt",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 3,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),                  // 0: ctx ref
            Inst::new(Op::RefLoad, 1, 0),                    // 1: ctx handle
            Inst::new(Op::LoadLocal, 1, 0),                  // 2: entity
            Inst::new(Op::LocalCompLoadField, 0, opt_meter), // 3: tag
            Inst::new(Op::PushConst, 0, u1),                 // 4: u32(1)
            Inst::new(
                Op::Cmp,
                (mirvm::num::CmpOp::Eq as u8) << 4 | mirvm::num::NumKind::U32 as u8,
                0,
            ), // 5: tag == 1
            Inst::new(Op::JumpIfFalse, 0, 13),               // 6: if false -> pc 13 (push 0)
            Inst::new(Op::LoadLocal, 1, 0),                  // 7: entity
            Inst::new(Op::LocalCompLoadField, 1, opt_meter), // 8: handle
            Inst::new(Op::StoreLocal, 2, 0),                 // 9: local[2] = handle
            Inst::new(Op::ModelRef, 0x80 | 2, 0),            // 10: &handle.value
            Inst::new(Op::RefLoad, 1, 0),                    // 11: value
            Inst::new(Op::Jump, 0, 14),                      // 12 -> pc 14 (draw)
            Inst::new(Op::PushConst, 0, c0),                 // 13: default 0
            Inst::new(Op::NativeCall, 0, draw_imp),          // 14: draw(ctx, val)
            Inst::op(Op::Ret),                               // 15
        ],
    );
    let view_name = b.add_str("OptMeterView");
    b.add_view(ViewSchema {
        name_str_idx: view_name,
        component: opt_meter,
        fn_idx: paint,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: Vec::new(),
        watches: vec![ViewModelWatch {
            flags: ViewModelWatch::OPTIONAL,
            source: 0,
            model: ca,
            field: 0,
        }],
    });

    let mut vm = new_app();
    install_vm_with_test_paint(&mut vm);
    let vroot = vm.spawn_root().id();
    let ve = vm.compose(vroot, |tree| tree.spawn(style_box(32, 32)));
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(b.encode())).expect("load");
    let slot_a = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(mod_id, "CounterA")
        .unwrap();
    let slot_b = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(mod_id, "CounterB")
        .unwrap();
    let handle_a = Val::handle(mirvm::val::HandleKind::ModelSlot, slot_a.0);
    let handle_b = Val::handle(mirvm::val::HandleKind::ModelSlot, slot_b.0);
    let opt_key = dyn_key(&vm, mod_id, opt_meter);
    let set_vm_opt = |app: &mut TestApp, handle: Option<Val>| {
        let (tag, val) = match handle {
            Some(h) => (Val::u32(1), h),
            None => (Val::u32(0), Val::UNIT),
        };
        assert!(app.world.insert_dynamic(
            ve,
            opt_key,
            VmComponentInstance {
                module_id: mod_id,
                type_id: opt_meter,
                fields: mirvm::runtime::VmFieldStorage::Inline {
                    fields: [tag, val, Val::UNIT, Val::UNIT],
                    len: 2,
                },
            },
        ));
    };

    // Start with None: initial paint matches, neither counter triggers repaint.
    set_vm_opt(&mut vm, None);
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));
    nc1.set_value(3);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_a", &[Val::i32(3)]).unwrap();
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    // Bind to handle A: repaints, then A triggers and B does not.
    native.world.insert(
        ne,
        NativeOptionalMeter {
            counter: Some(nc1.clone()),
        },
    );
    set_vm_opt(&mut vm, Some(handle_a));
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    nc2.set_value(10);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_b", &[Val::i32(10)]).unwrap();
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    nc1.set_value(4);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_a", &[Val::i32(4)]).unwrap();
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    // Rebind to handle B: A stops triggering, B starts triggering!
    native.world.insert(
        ne,
        NativeOptionalMeter {
            counter: Some(nc2.clone()),
        },
    );
    set_vm_opt(&mut vm, Some(handle_b));
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    nc1.set_value(5);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_a", &[Val::i32(5)]).unwrap();
    assert!(
        !repaints(&mut native),
        "old handle stopped triggering native"
    );
    assert!(!repaints(&mut vm), "old handle stopped triggering vm");

    nc2.set_value(11);
    VmRuntime::call_named(&mut vm.world, mod_id, "set_b", &[Val::i32(11)]).unwrap();
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));
}

// ---------------------------------------------------------------------------
// Native reference declarations for (b) query parity
// ---------------------------------------------------------------------------

#[mirui::component]
struct NativeTarget {
    level: i32,
}

#[mirui::component]
struct NativeUnrelated {
    level: i32,
}

#[mirui::component]
struct NativeFollower {
    target: Entity,
}

#[mirui::view(component = NativeFollower, priority = 70)]
fn native_follower(follower: component!(), targets: query!(NativeTarget), paint: paint!()) {
    let level = targets.get(follower.target).map_or(0, |t| t.level);
    fill_level(paint, level);
}

#[mirui::component]
struct NativeSumBadge;

#[mirui::view(component = NativeSumBadge, priority = 70)]
fn native_sum_badge(targets: query!(NativeTarget), paint: paint!()) {
    let mut sum = 0;
    for t in targets {
        sum += t.level;
    }
    fill_level(paint, sum);
}

#[mirui::component]
struct NativeLocalBadge;

#[mirui::view(component = NativeLocalBadge, priority = 70)]
fn native_local_badge(entity: entity!(), targets: query!(NativeTarget), paint: paint!()) {
    let level = targets.get(entity).map_or(0, |t| t.level);
    fill_level_logged(paint, level);
}

#[mirui::component]
struct NativeStyleFollower {
    target: Entity,
}

#[mirui::view(component = NativeStyleFollower, priority = 70)]
fn native_style_follower(follower: component!(), styles: query!(Style), paint: paint!()) {
    let width = styles
        .get(follower.target)
        .map_or(0, |s| s.border_width.to_int());
    fill_level(paint, width);
}

fn build_cross_query_module(alt_paint: bool) -> Vec<u8> {
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::ECS_SYSTEMS),
    );
    let tp_desc = paint_ext::TestPaint::description();
    let tp_dep = b.add_native_dependency(tp_desc.namespace, tp_desc.version, tp_desc.fingerprint);
    let draw_fn = if alt_paint { "draw_alt" } else { "draw_level" };
    let draw_imp = b.add_native_import(tp_dep, test_paint_id(draw_fn), 2, 0);
    let c0 = b.add_const(Val::i32(0));

    let f_target = b.add_str("target");
    let follower = b.add_component("Follower", vec![plain_field(f_target)]);
    let f_level = b.add_str("level");
    let target = b.add_component("Target", vec![plain_field(f_level)]);
    let _unrelated = b.add_component("Unrelated", vec![plain_field(f_level)]);

    let paint = b.add_function_slots(
        "paint_follower",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 3,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),                 // 0: ctx ref
            Inst::new(Op::RefLoad, 1, 0),                   // 1: ctx handle
            Inst::new(Op::LoadLocal, 1, 0),                 // 2: entity
            Inst::new(Op::LocalCompLoadField, 0, follower), // 3: follower.target
            Inst::new(Op::StoreLocal, 2, 0),                // 4: local[2] = target
            Inst::new(Op::LoadLocal, 2, 0),                 // 5: target
            Inst::new(Op::HasComponent, 0, target),         // 6: has Target?
            Inst::new(Op::JumpIfFalse, 0, 11),              // 7 -> pc 11 (push 0)
            Inst::new(Op::LoadLocal, 2, 0),                 // 8: target
            Inst::new(Op::LocalCompLoadField, 0, target),   // 9: target.level
            Inst::new(Op::Jump, 0, 12),                     // 10 -> pc 12 (draw)
            Inst::new(Op::PushConst, 0, c0),                // 11: 0
            Inst::new(Op::NativeCall, 0, draw_imp),         // 12: draw(ctx, level)
            Inst::op(Op::Ret),                              // 13
        ],
    );

    let view_name = b.add_str("FollowerView");
    b.add_view(ViewSchema {
        name_str_idx: view_name,
        component: follower,
        fn_idx: paint,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: vec![target],
        watches: Vec::new(),
    });
    b.encode()
}

#[test]
fn view_querying_another_entity_matches_native_triggers_and_pixels() {
    let mut native = new_app();
    native.with_widget(native_follower::view());
    let nroot = native.spawn_root().id();
    let (n_follower, n_target, n_extra) = native.compose(nroot, |tree| {
        (
            tree.spawn(style_box(32, 32)),
            tree.spawn(style_box(8, 8)),
            tree.spawn(style_box(8, 8)),
        )
    });
    native.world.insert(n_target, NativeTarget { level: 2 });
    native.world.insert(n_target, NativeUnrelated { level: 1 });
    native.world.insert(n_extra, NativeTarget { level: 1 });
    native
        .world
        .insert(n_follower, NativeFollower { target: n_target });

    let mut vm = new_app();
    install_vm_with_test_paint(&mut vm);
    let vroot = vm.spawn_root().id();
    let (v_follower, v_target, v_extra) = vm.compose(vroot, |tree| {
        (
            tree.spawn(style_box(32, 32)),
            tree.spawn(style_box(8, 8)),
            tree.spawn(style_box(8, 8)),
        )
    });
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(build_cross_query_module(false)))
        .expect("load cross query module");
    let follower_key = dyn_key(&vm, mod_id, 0);
    let target_key = dyn_key(&vm, mod_id, 1);
    let unrelated_key = dyn_key(&vm, mod_id, 2);
    let put_i32 = |app: &mut TestApp, entity: Entity, type_id: u16, key, v: i32| {
        assert!(app.world.insert_dynamic(
            entity,
            key,
            VmComponentInstance {
                module_id: mod_id,
                type_id,
                fields: mirvm::runtime::VmFieldStorage::Inline {
                    fields: [Val::i32(v), Val::UNIT, Val::UNIT, Val::UNIT],
                    len: 1,
                },
            },
        ));
    };
    put_i32(&mut vm, v_target, 1, target_key, 2);
    put_i32(&mut vm, v_target, 2, unrelated_key, 1);
    put_i32(&mut vm, v_extra, 1, target_key, 1);
    assert!(vm.world.insert_dynamic(
        v_follower,
        follower_key,
        VmComponentInstance {
            module_id: mod_id,
            type_id: 0,
            fields: mirvm::runtime::VmFieldStorage::Inline {
                fields: [Val::from_entity(v_target), Val::UNIT, Val::UNIT, Val::UNIT],
                len: 1,
            },
        },
    ));

    // Frame 0: initial paint matches byte-for-byte.
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    let frame0 = framebuffer(&mut native);
    assert_eq!(framebuffer(&mut vm), frame0);

    // Frame 1: idle — neither repaints.
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    // Frame 2: unrelated component on target entity changes — neither repaints!
    native
        .world
        .get_mut::<NativeUnrelated>(n_target)
        .unwrap()
        .level = 99;
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(v_target, unrelated_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(99);
    assert!(!repaints(&mut native), "native ignores unrelated component");
    assert!(!repaints(&mut vm), "vm ignores unrelated component");

    // Frame 3: target entity's `Target.level` changes — BOTH repaint on this
    // exact frame and produce identical updated pixels!
    native
        .world
        .get_mut::<NativeTarget>(n_target)
        .unwrap()
        .level = 7;
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(v_target, target_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(7);
    assert!(
        repaints(&mut native),
        "native repaints when queried target changes"
    );
    assert!(repaints(&mut vm), "vm repaints when queried target changes");
    let frame3 = framebuffer(&mut native);
    assert_ne!(frame3, frame0);
    assert_eq!(framebuffer(&mut vm), frame3);

    // Frame 4: settled — neither repaints.
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    // Frame 5: a third entity's `Target` changes — BOTH repaint because the
    // cross-entity read widened query scope to Global!
    native.world.get_mut::<NativeTarget>(n_extra).unwrap().level = 3;
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(v_extra, target_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(3);
    assert!(repaints(&mut native), "native global scope repaints");
    assert!(repaints(&mut vm), "vm global scope repaints");
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    // Frame 6: steady-state query-triggered repaint allocates 0 bytes!
    let allocs = tracked_allocations(|| {
        vm.world
            .get_dynamic_mut::<VmComponentInstance>(v_target, target_key)
            .unwrap()
            .fields
            .as_mut_slice()[0] = Val::i32(8);
        assert!(repaints(&mut vm));
    });
    assert_eq!(
        allocs, 0,
        "steady-state query-triggered paint must not allocate"
    );
    native
        .world
        .get_mut::<NativeTarget>(n_target)
        .unwrap()
        .level = 8;
    assert!(repaints(&mut native));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    // Hot reload keeps query tracking working with the new paint function.
    let reloaded_mod = Module::from_mrvm(build_cross_query_module(true)).expect("verify");
    VmRuntime::reload_module(&mut vm.world, mod_id, &reloaded_mod).expect("reload");
    assert!(repaints(&mut vm));
    let reloaded = framebuffer(&mut vm);
    assert_ne!(reloaded, framebuffer(&mut native));
    assert!(!repaints(&mut vm));
    let target_key_after = dyn_key(&vm, mod_id, 1);
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(v_target, target_key_after)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(9);
    assert!(
        repaints(&mut vm),
        "reloaded view still observes queried type"
    );
    assert_ne!(framebuffer(&mut vm), reloaded);

    // Unload removes view; no further repaints.
    assert!(VmRuntime::unload(&mut vm.world, mod_id));
    assert!(repaints(&mut vm));
    assert!(!repaints(&mut vm));
}

#[test]
fn view_iterating_query_and_local_query_match_native_scope_parity() {
    // 1. Query iteration (`QueryOpen`/`QueryNext`) matches `native_sum_badge`.
    let mut native = new_app();
    native.with_widget(native_sum_badge::view());
    let nroot = native.spawn_root().id();
    let (n_badge, n_a, n_b) = native.compose(nroot, |tree| {
        (
            tree.spawn(style_box(32, 32)),
            tree.spawn(style_box(4, 4)),
            tree.spawn(style_box(4, 4)),
        )
    });
    native.world.insert(n_badge, NativeSumBadge);
    native.world.insert(n_a, NativeTarget { level: 2 });
    native.world.insert(n_b, NativeTarget { level: 3 });

    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::ECS_SYSTEMS),
    );
    let tp_desc = paint_ext::TestPaint::description();
    let tp_dep = b.add_native_dependency(tp_desc.namespace, tp_desc.version, tp_desc.fingerprint);
    let draw_imp = b.add_native_import(tp_dep, test_paint_id("draw_level"), 2, 0);
    let c0 = b.add_const(Val::i32(0));
    let badge = b.add_component("SumBadge", Vec::new());
    let f_level = b.add_str("level");
    let target = b.add_component("Target", vec![plain_field(f_level)]);
    let paint_sum = b.add_function_slots(
        "paint_sum",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 4,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::PushConst, 0, c0),              // 0
            Inst::new(Op::StoreLocal, 2, 0),              // 1: sum = 0
            Inst::new(Op::QueryOpen, 0, target),          // 2: open cursor 0 on Target
            Inst::new(Op::QueryNext, 0, 0),               // 3: next entity or None
            Inst::op(Op::Dup),                            // 4
            Inst::op(Op::IsNone),                         // 5
            Inst::new(Op::JumpIfTrue, 0, 14),             // 6 -> pc 14 (done)
            Inst::new(Op::StoreLocal, 3, 0),              // 7: cur = entity
            Inst::new(Op::LoadLocal, 2, 0),               // 8: sum
            Inst::new(Op::LoadLocal, 3, 0),               // 9: cur
            Inst::new(Op::LocalCompLoadField, 0, target), // 10: cur.level
            Inst::new(
                Op::Arith,
                (mirvm::num::ArithOp::Add as u8) << 4 | mirvm::num::NumKind::I32 as u8,
                0,
            ), // 11
            Inst::new(Op::StoreLocal, 2, 0),              // 12: sum = sum + level
            Inst::new(Op::Jump, 0, 3),                    // 13 -> loop
            Inst::op(Op::Pop),                            // 14: pop None
            Inst::new(Op::QueryClose, 0, 0),              // 15
            Inst::new(Op::LoadLocal, 0, 0),               // 16: ctx ref
            Inst::new(Op::RefLoad, 1, 0),                 // 17: ctx handle
            Inst::new(Op::LoadLocal, 2, 0),               // 18: sum
            Inst::new(Op::NativeCall, 0, draw_imp),       // 19
            Inst::op(Op::Ret),                            // 20
        ],
    );
    let view_name = b.add_str("SumBadgeView");
    b.add_view(ViewSchema {
        name_str_idx: view_name,
        component: badge,
        fn_idx: paint_sum,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: vec![target],
        watches: Vec::new(),
    });

    let mut vm = new_app();
    install_vm_with_test_paint(&mut vm);
    let vroot = vm.spawn_root().id();
    let (v_badge, v_a, v_b) = vm.compose(vroot, |tree| {
        (
            tree.spawn(style_box(32, 32)),
            tree.spawn(style_box(4, 4)),
            tree.spawn(style_box(4, 4)),
        )
    });
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(b.encode())).expect("load");
    let badge_key = dyn_key(&vm, mod_id, badge);
    let target_key = dyn_key(&vm, mod_id, target);
    assert!(vm.world.insert_dynamic(
        v_badge,
        badge_key,
        VmComponentInstance {
            module_id: mod_id,
            type_id: badge,
            fields: mirvm::runtime::VmFieldStorage::Inline {
                fields: [Val::UNIT; 4],
                len: 0,
            },
        },
    ));
    for (e, v) in [(v_a, 2), (v_b, 3)] {
        assert!(vm.world.insert_dynamic(
            e,
            target_key,
            VmComponentInstance {
                module_id: mod_id,
                type_id: target,
                fields: mirvm::runtime::VmFieldStorage::Inline {
                    fields: [Val::i32(v), Val::UNIT, Val::UNIT, Val::UNIT],
                    len: 1,
                },
            },
        ));
    }

    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    native.world.get_mut::<NativeTarget>(n_b).unwrap().level = 8;
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(v_b, target_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(8);
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    assert_eq!(framebuffer(&mut vm), framebuffer(&mut native));

    // 2. Local-only query (`HasComponent` + `LocalCompLoadField` on `entity`
    //    itself): place two siblings side-by-side at x=0 and x=16; mutating
    //    `Target` on `a` repaints ONLY `a` (x=0), NOT `b` (x=16)!
    let mut nat_local = new_app();
    nat_local.with_widget(native_local_badge::view());
    let nl_root = nat_local.spawn_root().direction(FlexDirection::Row).id();
    let (nl_a, nl_b) = nat_local.compose(nl_root, |tree| {
        (tree.spawn(style_box(16, 16)), tree.spawn(style_box(16, 16)))
    });
    for e in [nl_a, nl_b] {
        nat_local.world.insert(e, NativeLocalBadge);
        nat_local.world.insert(e, NativeTarget { level: 1 });
    }
    take_painted_x();
    nat_local.render_dirty().unwrap();
    assert_eq!(take_painted_x(), [0, 16]);

    let mut bl = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::ECS_SYSTEMS));
    let tp_dep = bl.add_native_dependency(tp_desc.namespace, tp_desc.version, tp_desc.fingerprint);
    let draw_logged_imp = bl.add_native_import(tp_dep, test_paint_id("draw_logged"), 2, 0);
    let c0 = bl.add_const(Val::i32(0));
    let lbadge = bl.add_component("LocalBadge", Vec::new());
    let f_level = bl.add_str("level");
    let ltarget = bl.add_component("Target", vec![plain_field(f_level)]);
    let paint_local = bl.add_function_slots(
        "paint_local",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 2,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),                // 0
            Inst::new(Op::RefLoad, 1, 0),                  // 1
            Inst::new(Op::LoadLocal, 1, 0),                // 2: entity (self)
            Inst::new(Op::HasComponent, 0, ltarget),       // 3
            Inst::new(Op::JumpIfFalse, 0, 8),              // 4 -> pc 8 (push 0)
            Inst::new(Op::LoadLocal, 1, 0),                // 5: entity (self)
            Inst::new(Op::LocalCompLoadField, 0, ltarget), // 6
            Inst::new(Op::Jump, 0, 9),                     // 7 -> pc 9 (draw)
            Inst::new(Op::PushConst, 0, c0),               // 8
            Inst::new(Op::NativeCall, 0, draw_logged_imp), // 9
            Inst::op(Op::Ret),                             // 10
        ],
    );
    let lname = bl.add_str("LocalBadgeView");
    bl.add_view(ViewSchema {
        name_str_idx: lname,
        component: lbadge,
        fn_idx: paint_local,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: vec![ltarget],
        watches: Vec::new(),
    });

    let mut vm_local = new_app();
    install_vm_with_test_paint(&mut vm_local);
    let vl_root = vm_local.spawn_root().direction(FlexDirection::Row).id();
    let (vl_a, vl_b) = vm_local.compose(vl_root, |tree| {
        (tree.spawn(style_box(16, 16)), tree.spawn(style_box(16, 16)))
    });
    let lmod = VmRuntime::load_mrvm(&mut vm_local.world, Rc::from(bl.encode())).expect("load");
    let lbadge_key = dyn_key(&vm_local, lmod, lbadge);
    let ltarget_key = dyn_key(&vm_local, lmod, ltarget);
    for e in [vl_a, vl_b] {
        assert!(vm_local.world.insert_dynamic(
            e,
            lbadge_key,
            VmComponentInstance {
                module_id: lmod,
                type_id: lbadge,
                fields: mirvm::runtime::VmFieldStorage::Inline {
                    fields: [Val::UNIT; 4],
                    len: 0,
                },
            },
        ));
        assert!(vm_local.world.insert_dynamic(
            e,
            ltarget_key,
            VmComponentInstance {
                module_id: lmod,
                type_id: ltarget,
                fields: mirvm::runtime::VmFieldStorage::Inline {
                    fields: [Val::i32(1), Val::UNIT, Val::UNIT, Val::UNIT],
                    len: 1,
                },
            },
        ));
    }
    take_painted_x();
    vm_local.render_dirty().unwrap();
    assert_eq!(take_painted_x(), [0, 16]);

    // Mutate `Target` on `a`: BOTH native and VM repaint ONLY `a` (x=0), NOT `b` (x=16)!
    nat_local.world.get_mut::<NativeTarget>(nl_a).unwrap().level = 4;
    nat_local.render_dirty().unwrap();
    let nat_painted = take_painted_x();
    assert_eq!(nat_painted, [0], "native local view repaints only entity a");

    vm_local
        .world
        .get_dynamic_mut::<VmComponentInstance>(vl_a, ltarget_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(4);
    vm_local.render_dirty().unwrap();
    let vm_painted = take_painted_x();
    assert_eq!(
        vm_painted, nat_painted,
        "local VM view repaints only entity a, matching native"
    );
    assert_eq!(framebuffer(&mut vm_local), framebuffer(&mut nat_local));
}

#[test]
fn view_querying_native_component_and_unlinked_rejection() {
    let (style_query_id, style_bw_id) = mirui_style_query_and_border_width();
    let mirui_desc = mirui::api::Mirui::description();
    let tp_desc = paint_ext::TestPaint::description();

    let mut native = new_app();
    native.with_widget(native_style_follower::view());
    let nroot = native.spawn_root().id();
    let (n_follower, n_other) = native.compose(nroot, |tree| {
        let f = tree.spawn(style_box(32, 32));
        let mut s = style_box(8, 8);
        s.border_width = Fixed::from_int(3);
        let o = tree.spawn(s);
        (f, o)
    });
    native
        .world
        .insert(n_follower, NativeStyleFollower { target: n_other });
    native.world.insert(n_other, NativeUnrelated { level: 0 });

    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::HOST_READ)
            .union(CapabilityMask::ECS_SYSTEMS),
    );
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let tp_dep = b.add_native_dependency(tp_desc.namespace, tp_desc.version, tp_desc.fingerprint);
    let style_q_imp = b.add_native_import(m_dep, style_query_id, 0, 0);
    let style_bw_imp = b.add_native_import(m_dep, style_bw_id, 1, 1);
    let draw_imp = b.add_native_import(tp_dep, test_paint_id("draw_level"), 2, 0);
    let c0 = b.add_const(Val::i32(0));
    let f_target = b.add_str("target");
    let follower = b.add_component("StyleFollower", vec![plain_field(f_target)]);
    let style_tag = b.add_component("StyleTag", Vec::new());
    let paint = b.add_function_slots(
        "paint_style_follower",
        FunctionFlags::SCOPED_STRINGS,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 3,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),                                // 0
            Inst::new(Op::RefLoad, 1, 0),                                  // 1: ctx handle
            Inst::new(Op::LoadLocal, 1, 0),                                // 2: entity
            Inst::new(Op::LocalCompLoadField, 0, follower),                // 3: target
            Inst::new(Op::StoreLocal, 2, 0),                               // 4: local[2] = target
            Inst::new(Op::LoadLocal, 2, 0),                                // 5
            Inst::new(Op::HasComponent, 0, NATIVE_COMP_BIT | style_q_imp), // 6
            Inst::new(Op::JumpIfFalse, 0, 12),                             // 7 -> pc 12 (push 0)
            Inst::new(Op::LoadLocal, 2, 0),                                // 8
            Inst::new(Op::NativeCall, 0, style_bw_imp),                    // 9: Fixed
            Inst::new(
                Op::Cast,
                (mirvm::num::NumKind::Fixed as u8) << 4 | mirvm::num::NumKind::I32 as u8,
                0,
            ), // 10: i32
            Inst::new(Op::Jump, 0, 13),                                    // 11 -> pc 13
            Inst::new(Op::PushConst, 0, c0),                               // 12
            Inst::new(Op::NativeCall, 0, draw_imp),                        // 13
            Inst::op(Op::Ret),                                             // 14
        ],
    );
    let vname = b.add_str("StyleFollowerView");
    b.add_view(ViewSchema {
        name_str_idx: vname,
        component: follower,
        fn_idx: paint,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: vec![NATIVE_COMP_BIT | style_q_imp],
        watches: Vec::new(),
    });

    let mut vm = new_app();
    install_vm_with_test_paint(&mut vm);
    let vroot = vm.spawn_root().id();
    let (v_follower, v_other) = vm.compose(vroot, |tree| {
        let f = tree.spawn(style_box(32, 32));
        let mut s = style_box(8, 8);
        s.border_width = Fixed::from_int(3);
        let o = tree.spawn(s);
        (f, o)
    });
    vm.world.insert(v_other, NativeUnrelated { level: 0 });
    let bytes: Rc<[u8]> = Rc::from(b.encode());
    let module = Module::from_mrvm(bytes.clone()).unwrap();
    let runtime = vm.world.resource::<VmRuntime>().unwrap();
    assert_eq!(
        tracked_allocations(|| runtime.check_native_imports(&module).unwrap()),
        0
    );
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, bytes).expect("load");
    let follower_key = dyn_key(&vm, mod_id, follower);
    let tag_key = dyn_key(&vm, mod_id, style_tag);
    assert!(vm.world.insert_dynamic(
        v_other,
        tag_key,
        VmComponentInstance {
            module_id: mod_id,
            type_id: style_tag,
            fields: mirvm::runtime::VmFieldStorage::Inline {
                fields: [Val::UNIT; 4],
                len: 0,
            },
        },
    ));
    assert!(vm.world.insert_dynamic(
        v_follower,
        follower_key,
        VmComponentInstance {
            module_id: mod_id,
            type_id: follower,
            fields: mirvm::runtime::VmFieldStorage::Inline {
                fields: [Val::from_entity(v_other), Val::UNIT, Val::UNIT, Val::UNIT],
                len: 1,
            },
        },
    ));

    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    let frame0 = framebuffer(&mut native);
    assert_eq!(framebuffer(&mut vm), frame0);

    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));
    native
        .world
        .get_mut::<NativeUnrelated>(n_other)
        .unwrap()
        .level = 42;
    vm.world.get_mut::<NativeUnrelated>(v_other).unwrap().level = 42;
    assert!(!repaints(&mut native));
    assert!(!repaints(&mut vm));

    native.world.get_mut::<Style>(n_other).unwrap().border_width = Fixed::from_int(6);
    vm.world.get_mut::<Style>(v_other).unwrap().border_width = Fixed::from_int(6);
    assert!(repaints(&mut native));
    assert!(repaints(&mut vm));
    let frame1 = framebuffer(&mut native);
    assert_ne!(frame1, frame0);
    assert_eq!(framebuffer(&mut vm), frame1);

    // Unlinked rejection: `query_deps` referencing a non-`ComponentQuery`
    // native import (here `style_bw_imp`) is rejected at load time.
    let mut bad = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::ECS_SYSTEMS));
    let m_dep = bad.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let non_query_imp = bad.add_native_import(m_dep, style_bw_id, 1, 1);
    let comp = bad.add_component("Bad", Vec::new());
    let nop = bad.add_function_slots(
        "nop",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 2,
            max_stack: 1,
        },
        vec![Inst::op(Op::Ret)],
    );
    let name = bad.add_str("BadView");
    bad.add_view(ViewSchema {
        name_str_idx: name,
        component: comp,
        fn_idx: nop,
        priority: 70,
        invalidation: ViewSchema::VISUAL,
        query_deps: vec![NATIVE_COMP_BIT | non_query_imp],
        watches: Vec::new(),
    });
    let bytes: Rc<[u8]> = Rc::from(bad.encode());
    let module = Module::from_mrvm(bytes.clone()).unwrap();
    use mirvm::native::{NativeCalls, NativeDependency, NativeMismatch, NativeSupport};
    let required = NativeDependency {
        namespace: mirui_desc.namespace,
        version: mirui_desc.version,
        fingerprint: mirui_desc.fingerprint,
    };
    let calls = [style_bw_id];
    let remote = NativeSupport::new(required, NativeCalls::Selected(&calls), &[]).unwrap();
    let issues = module.native_issues(&[remote]).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].reason,
        NativeMismatch::NotComponent {
            import: non_query_imp,
            local_id: style_bw_id
        }
    );
    let checked = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .check_native_imports(&module);
    let err = VmRuntime::load_mrvm(&mut vm.world, bytes).unwrap_err();
    assert_eq!(checked, Err(err.clone()));
    assert!(
        matches!(err, VmError::ImportNotLinked { index } if index == non_query_imp),
        "expected ImportNotLinked, got {err:?}"
    );
}
