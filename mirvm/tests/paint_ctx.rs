#![cfg(feature = "std")]
//! A paint function receives the frame's `PaintCtx` as a `&mut PaintCtx`,
//! a reference to a slot holding a handle lent for that call: its described
//! methods reach the context, and the handle stops working when the call
//! returns.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mirui::api::{ApiType, CallableRef, NativeApi, TyRef};
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::prelude::*;
use mirui::types::Rect;
use mirui::ui::view::PaintCtx;
use mirvm::format::{FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
use mirvm::native::Trap;
use mirvm::{FnId, ModuleId, TrapCode, Val, VmError, VmRuntime};

#[mirui::component]
struct Probe;

/// What the next paint calls: a function and the arguments after the
/// handle.
#[derive(Clone, Copy)]
struct Call {
    module: ModuleId,
    func: FnId,
    extra: Option<Val>,
}

thread_local! {
    static CALL: Cell<Option<Call>> = const { Cell::new(None) };
    static RESULTS: RefCell<Vec<Result<[Val; 4], VmError>>> = const { RefCell::new(Vec::new()) };
}

fn render(world: &World, entity: Entity, paint: &mut PaintCtx<'_>) {
    let Some(call) = CALL.with(Cell::get) else {
        return;
    };
    let mut out = [Val::UNIT; 4];
    let extra: &[Val] = match &call.extra {
        Some(val) => core::slice::from_ref(val),
        None => &[],
    };
    let result = VmRuntime::call_paint(
        world,
        call.module,
        call.func,
        entity,
        paint,
        extra,
        &mut out,
    );
    RESULTS.with(|r| r.borrow_mut().push(result.map(|_| out)));
}

#[mirui::compose]
fn scene() {
    ui! {
        View (width: 64, height: 64) {
            View (width: 10, height: 6) [ Probe ]
        }
    };
}

/// The local id of `PaintCtx::name` in the mirui description.
fn method(name: &str) -> u16 {
    let desc = mirui::api::Mirui::description();
    let paint = <PaintCtx<'static> as ApiType>::TY;
    desc.callables()
        .find_map(|(id, callable)| match callable {
            CallableRef::Method { owner, item } if owner.self_ty == paint && item.name == name => {
                Some(id)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("PaintCtx::{name} is described"))
}

struct Fns {
    rect: FnId,
    escape: FnId,
    use_kept: FnId,
    flag: FnId,
}

fn module() -> (Vec<u8>, Fns) {
    let rect_slots = <Rect as ApiType>::SLOTS as u16;
    let mut b = ModuleBuilder::new();
    let desc = mirui::api::Mirui::description();
    let dep = b.add_native_dependency("mirui", desc.version, desc.fingerprint);
    let rect = b.add_native_import(dep, method("rect"), 1, rect_slots);
    let set_bg = b.add_native_import(dep, method("set_background_handled"), 2, 1);
    let get_bg = b.add_native_import(dep, method("background_handled"), 1, 1);
    let slots = |param_slots, ret_slots| FunctionSlots {
        param_slots,
        ret_slots,
        local_slots: param_slots,
        max_stack: 8,
    };
    let mut add =
        |name, s, code| FnId(b.add_function_slots(name, FunctionFlags::SCOPED_STRINGS, s, code));
    let fns = Fns {
        rect: add(
            "rect",
            slots(1, rect_slots),
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::RefLoad, 1, 0),
                Inst::new(Op::NativeCall, 0, rect),
                Inst::op(Op::Ret),
            ],
        ),
        escape: add(
            "escape",
            slots(1, 1),
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::RefLoad, 1, 0),
                Inst::op(Op::Ret),
            ],
        ),
        use_kept: add(
            "use_kept",
            slots(2, rect_slots),
            vec![
                Inst::new(Op::LoadLocal, 1, 0),
                Inst::new(Op::NativeCall, 0, rect),
                Inst::op(Op::Ret),
            ],
        ),
        flag: add(
            "flag",
            slots(1, 1),
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::RefLoad, 1, 0),
                Inst::op(Op::PushTrue),
                Inst::new(Op::NativeCall, 0, set_bg),
                Inst::new(Op::NativeCall, 0, get_bg),
                Inst::op(Op::Ret),
            ],
        ),
    };
    (b.encode(), fns)
}

type TestApp =
    App<mirui::surface::framebuf::FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;

fn setup() -> (TestApp, ModuleId, Fns) {
    let (bytes, fns) = module();
    let mut app = App::headless(64, 64);
    app.with_default_widgets()
        .with_widget(mirui::__macro_support::assemble_view::<Probe>(
            mirui::__macro_support::ViewDescriptor {
                name: "Probe",
                paint: Some((70, render)),
                attach: None,
                input: None,
                observation: None,
                query_dependencies: &[],
                systems: &[],
                invalidation: mirui::ui::ViewInvalidation::Visual,
            },
        ));
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).expect("load");
    let root = app.spawn_root().id();
    app.compose(root, scene());
    (app, id, fns)
}

fn paint(app: &mut TestApp, call: Call) -> Result<[Val; 4], VmError> {
    CALL.with(|c| c.set(Some(call)));
    RESULTS.with(|r| r.borrow_mut().clear());
    app.render().unwrap();
    CALL.with(|c| c.set(None));
    let mut results = RESULTS.with(|r| r.take());
    assert_eq!(results.len(), 1, "one paint of the probe");
    results.pop().unwrap()
}

fn invalid_handle<T>(result: &Result<T, VmError>) -> bool {
    matches!(
        result,
        Err(VmError::Trap(info)) if info.code == TrapCode::Native(Trap::InvalidHandle)
    )
}

#[test]
fn the_described_methods_reach_the_lent_context() {
    let (mut app, module, fns) = setup();
    let out = paint(
        &mut app,
        Call {
            module,
            func: fns.rect,
            extra: None,
        },
    )
    .unwrap();
    let fixed = |v: Val| v.as_fixed().unwrap();
    assert_eq!(fixed(out[2]), mirui::types::Fixed::from_int(10), "width");
    assert_eq!(fixed(out[3]), mirui::types::Fixed::from_int(6), "height");

    let out = paint(
        &mut app,
        Call {
            module,
            func: fns.flag,
            extra: None,
        },
    )
    .unwrap();
    assert_eq!(out[0].as_bool(), Ok(true));
}

#[test]
fn a_handle_kept_past_its_call_traps() {
    let (mut app, module, fns) = setup();
    let kept = paint(
        &mut app,
        Call {
            module,
            func: fns.escape,
            extra: None,
        },
    )
    .unwrap()[0];
    // Used in a later paint call, alongside that call's own handle.
    let later = paint(
        &mut app,
        Call {
            module,
            func: fns.use_kept,
            extra: Some(kept),
        },
    );
    assert!(invalid_handle(&later), "{later:?}");
    // Used outside paint.
    let mut out = [Val::UNIT; 4];
    let outside = VmRuntime::call_slots(
        &mut app.world,
        module,
        fns.use_kept,
        &[kept, kept],
        &mut out,
    );
    assert!(invalid_handle(&outside), "{outside:?}");
}

#[test]
fn paint_ctx_is_described_as_a_lent_type() {
    let desc = mirui::api::Mirui::description();
    let ty = desc.find_type("PaintCtx").expect("described");
    assert!(matches!(ty.kind, mirui::api::TypeKind::Opaque { slots: 1 }));
    assert!(matches!(
        <PaintCtx<'static> as ApiType>::TY,
        TyRef::Named(_)
    ));
    for name in [
        "rect",
        "clip",
        "transform",
        "quad",
        "state",
        "output_scale",
        "request_frame",
        "background_handled",
        "set_background_handled",
    ] {
        method(name);
    }
}
