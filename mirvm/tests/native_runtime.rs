#![cfg(feature = "std")]
//! Native calls inside VM callbacks: callback-scoped command staging (D6),
//! the dispatched event, opaque handle lifetimes, heap reclaim on reload and
//! a run under tight host-chosen limits.

use std::rc::Rc;

use mirui::api::{CallableRef, NativeApi};
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::IdMap;
use mirui_schema::event::EventId;
use mirui_schema::prop::PropertyEffectRole;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema,
    ModuleBuilder, Op,
};
use mirvm::native::{NativeCx, NativeThunk, Trap, VmAbi, VmCallable};
use mirvm::num::{CmpOp, NumKind};
use mirvm::runtime::{FnId, ModuleId, VmLimits, VmRuntime};
use mirvm::val::{Val, ValTag};

fn mirui_spawn_fn(b: &mut ModuleBuilder, m_dep: u16, widget_name: &str) -> u16 {
    let desc = mirui::api::Mirui::description();
    let callable_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == widget_name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing WidgetSpawn for {widget_name}"));
    let imp = b.add_native_import(m_dep, callable_id, 1, 1);
    b.add_function(
        widget_name,
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, imp),
            Inst::op(Op::ReturnVal),
        ],
    )
}

fn mirui_apply_text_import(b: &mut ModuleBuilder, m_dep: u16) -> u16 {
    let desc = mirui::api::Mirui::description();
    let callable_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "apply_text_str" => Some(id),
            _ => None,
        })
        .expect("apply_text_str");
    b.add_native_import(m_dep, callable_id, 2, 1)
}

fn register_id(world: &mut World, name: &'static str, entity: Entity) {
    if world.resource::<IdMap>().is_none() {
        world.insert_resource(IdMap::new());
    }
    world
        .resource_mut::<IdMap>()
        .unwrap()
        .insert(std::borrow::Cow::Borrowed(name), entity);
}

mod ext {
    use mirui::__macro_support::DeferredCommands;
    use mirui::ecs::{CommandCommitError, DeferredOperation, Entity, World};
    use mirui::native;

    /// Commands the tests stage, recorded in order.
    #[derive(Default)]
    pub struct Log(pub Vec<i32>);

    struct Push(i32);

    impl DeferredOperation for Push {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            if let Some(log) = world.resource_mut::<Log>() {
                log.0.push(self.0);
            }
            Ok(())
        }
    }

    struct PushAlive(Entity);

    impl DeferredOperation for PushAlive {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            let alive = i32::from(world.is_alive(self.0));
            if let Some(log) = world.resource_mut::<Log>() {
                log.0.push(alive);
            }
            Ok(())
        }
    }

    pub trait LogCommands {
        fn log(&mut self, value: i32);
        /// Logs 1 if `entity` is alive when the command applies, else 0.
        fn log_alive(&mut self, entity: Entity);
    }

    #[native]
    impl LogCommands for DeferredCommands<'_> {
        fn log(&mut self, value: i32) {
            self.enqueue(Push(value));
        }

        fn log_alive(&mut self, entity: Entity) {
            self.enqueue(PushAlive(entity));
        }
    }

    #[native(namespace = "vmrt", opaque)]
    #[derive(Clone)]
    pub struct Token(pub Vec<i32>);

    #[native]
    impl Token {
        pub fn new(value: i32) -> Token {
            Token(vec![value])
        }

        pub fn value(&self) -> i32 {
            self.0.first().copied().unwrap_or_default()
        }
    }

    /// A resource the world may or may not hold.
    #[native(namespace = "vmrt", resource)]
    #[derive(Clone, Copy)]
    pub struct Speed(pub i32);

    /// Placeholder; tests replace its thunk with one that reads the event.
    #[native]
    pub fn tap_x() -> i32 {
        0
    }

    /// Placeholder; tests replace its thunk with one that calls a closure.
    #[native]
    pub fn repeat() -> i32 {
        0
    }

    mirui::native_manifest! {
        pub VmRt;
        namespace = "vmrt";
        version = 1;
        types: [Token];
        impls: [Token];
        fns: [tap_x, repeat];
        resources: [Speed];
        commands: [LogCommands_for_DeferredCommands];
    }
}

use ext::{Log, LogCommands, Speed, VmRt};

/// Local ID of a callable of the test description.
fn local_id(name: &str) -> u16 {
    VmRt::description()
        .callables()
        .find(|(_, callable)| match callable {
            CallableRef::Fn { item: f, .. } | CallableRef::Command(f) => f.name == name,
            CallableRef::Method { item, .. } => item.name == name,
            _ => false,
        })
        .unwrap_or_else(|| panic!("no callable {name}"))
        .0
}

/// `tap_x` reading the dispatched `Tap`.
fn read_tap_x(cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    let tap = cx
        .event()?
        .downcast_ref::<mirui::input::event::gesture::Tap>()
        .ok_or(Trap::NoEvent)?;
    out[0] = Val::i32(tap.x.to_int());
    Ok(())
}

thread_local! {
    /// What each `cx.call` of [`repeat`] returned, in order.
    static CALLS: std::cell::RefCell<Vec<Result<i32, Trap>>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

/// `repeat(n, f: closure) -> i32`: for `i` in `0..n`, log `1000 + i`, then
/// call `f(i)`; returns the sum of the results. It keeps going after a
/// closure traps, as a careless native would.
fn repeat(cx: &mut NativeCx<'_>, args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    let n = args[0].as_i32().map_err(|_| Trap::BadSlot { index: 0 })?;
    let f = VmCallable::read(args, 1)?;
    let mut sum = 0;
    for i in 0..n {
        cx.commands()?.log(1000 + i);
        let mut result = [Val::UNIT];
        let call = cx
            .call(f, &[Val::i32(i)], &mut result)
            .map(|()| result[0].as_i32().unwrap_or_default());
        CALLS.with(|calls| calls.borrow_mut().push(call));
        match call {
            Ok(value) => sum += value,
            Err(Trap::Callback) => {}
            Err(other) => return Err(other),
        }
    }
    out[0] = Val::i32(sum);
    Ok(())
}

fn take_calls() -> Vec<Result<i32, Trap>> {
    CALLS.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
}

fn runtime(limits: VmLimits) -> VmRuntime {
    let mut rt = VmRuntime::new().with_vm_limits(limits);
    let mut thunks: Vec<NativeThunk> = VmRt::thunks::<VmAbi>().to_vec();
    thunks[usize::from(local_id("tap_x"))] = read_tap_x;
    thunks[usize::from(local_id("repeat"))] = repeat;
    rt.registry
        .register_native_parts(VmRt::description(), thunks)
        .unwrap();
    rt
}

const fn slots(
    param_slots: u16,
    ret_slots: u16,
    local_slots: u16,
    max_stack: u16,
) -> FunctionSlots {
    FunctionSlots {
        param_slots,
        ret_slots,
        local_slots,
        max_stack,
    }
}

struct Imports {
    log: u16,
    log_alive: u16,
    new_token: u16,
    token_value: u16,
    tap_x: u16,
    repeat: u16,
}

fn builder() -> (ModuleBuilder, Imports) {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let desc = VmRt::description();
    let dep = b.add_native_dependency("vmrt", desc.version, desc.fingerprint);
    let imports = Imports {
        log: b.add_native_import(dep, local_id("log"), 1, 0),
        log_alive: b.add_native_import(dep, local_id("log_alive"), 1, 0),
        new_token: b.add_native_import(dep, local_id("new"), 1, 1),
        token_value: b.add_native_import(dep, local_id("value"), 1, 1),
        tap_x: b.add_native_import(dep, local_id("tap_x"), 0, 1),
        repeat: b.add_native_import(dep, local_id("repeat"), 3, 1),
    };
    (b, imports)
}

fn log_calls(import: u16, values: &[i16]) -> Vec<Inst> {
    values
        .iter()
        .flat_map(|&v| {
            [
                Inst::new(Op::PushSmallI32, 0, v as u16),
                Inst::new(Op::NativeCall, 0, import),
            ]
        })
        .collect()
}

fn app_with(
    rt: VmRuntime,
    b: &ModuleBuilder,
) -> (
    App<impl mirui::surface::FramebufferAccess + use<>>,
    ModuleId,
) {
    let mut app = App::headless(64, 64);
    app.world.insert_resource(rt);
    app.world.insert_resource(Log::default());
    let module = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");
    (app, module)
}

fn log_of(world: &World) -> Vec<i32> {
    world.resource::<Log>().unwrap().0.clone()
}

#[test]
fn native_commands_commit_with_the_callback_and_drop_on_trap() {
    let (mut b, imports) = builder();
    let mut ok = log_calls(imports.log, &[1, 2, 3]);
    ok.push(Inst::op(Op::Ret));
    let ok = b.add_function_slots("ok", FunctionFlags::NONE, slots(0, 0, 0, 1), ok);
    let mut bad = log_calls(imports.log, &[7, 8]);
    bad.push(Inst::new(Op::Trap, 0, 1));
    let bad = b.add_function_slots("bad", FunctionFlags::NONE, slots(0, 0, 0, 1), bad);
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);

    // Native staging of the same commands, for comparison.
    let mut native = World::new();
    native.insert_resource(Log::default());
    mirui::api::__private::run_with_commands(&mut native, |_, mut commands| {
        commands.log(1);
        commands.log(2);
        commands.log(3);
    })
    .unwrap();

    VmRuntime::call_slots(&mut app.world, module, FnId(ok), &[], &mut []).unwrap();
    assert_eq!(log_of(&app.world), log_of(&native));

    let error = VmRuntime::call_slots(&mut app.world, module, FnId(bad), &[], &mut []).unwrap_err();
    assert!(matches!(error, VmError::Trap(info) if info.code == TrapCode::User(1)));
    assert_eq!(
        log_of(&app.world),
        vec![1, 2, 3],
        "a trap drops staged commands"
    );

    VmRuntime::call_slots(&mut app.world, module, FnId(ok), &[], &mut []).unwrap();
    assert_eq!(log_of(&app.world), vec![1, 2, 3, 1, 2, 3]);
}

#[test]
fn native_commands_without_capability_are_denied() {
    let (_, imports) = builder();
    let mut b = ModuleBuilder::new();
    let desc = VmRt::description();
    let dep = b.add_native_dependency("vmrt", desc.version, desc.fingerprint);
    let log = b.add_native_import(dep, local_id("log"), 1, 0);
    assert_eq!(log, imports.log);
    let mut code = log_calls(log, &[1]);
    code.push(Inst::op(Op::Ret));
    let f = b.add_function_slots("f", FunctionFlags::NONE, slots(0, 0, 0, 1), code);
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);
    let error = VmRuntime::call_slots(&mut app.world, module, FnId(f), &[], &mut []).unwrap_err();
    assert!(matches!(
        error,
        VmError::Trap(info) if matches!(info.code, TrapCode::Native(Trap::CapabilityDenied { .. }))
    ));
    assert!(log_of(&app.world).is_empty());
}

#[test]
fn event_handlers_see_the_dispatched_event() {
    let (mut b, imports) = builder();
    b.add_model(
        "Probe",
        false,
        &[("x", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0))],
    );
    // fn on_tap() { PROBE.x = tap_x(); commands.log(tap_x()) }
    let on_tap = b.add_function_slots(
        "on_tap",
        FunctionFlags::NONE,
        slots(0, 0, 0, 2),
        vec![
            Inst::new(Op::ModelRef, 0, 0),
            Inst::new(Op::NativeCall, 0, imports.tap_x),
            Inst::new(Op::RefStore, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.tap_x),
            Inst::new(Op::NativeCall, 0, imports.log),
            Inst::op(Op::Ret),
        ],
    );
    // fn on_doom() { log_alive(self); despawn(self); log_alive(self) } — the
    // VM despawn commits between the two native commands.
    let on_doom = b.add_function_slots(
        "on_doom",
        FunctionFlags::NONE,
        slots(0, 0, 0, 1),
        vec![
            Inst::op(Op::ReadSelfEntity),
            Inst::new(Op::NativeCall, 0, imports.log_alive),
            Inst::op(Op::ReadSelfEntity),
            Inst::op(Op::CmdDespawn),
            Inst::op(Op::ReadSelfEntity),
            Inst::new(Op::NativeCall, 0, imports.log_alive),
            Inst::op(Op::Ret),
        ],
    );
    let mirui_desc = mirui::api::Mirui::description();
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let spawn_button = mirui_spawn_fn(&mut b, m_dep, "Button");
    let tap_bind_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::EventBind(e) if e.name == "Tap" => Some(id),
            _ => None,
        })
        .expect("missing EventBind for Tap");
    let tap_bind_imp = b.add_native_import(m_dep, tap_bind_id, 1, 0);
    let tap_event_id = mirvm::format::ModuleEventSchema::NATIVE_BIND_BASE + tap_bind_imp;
    let blueprint = b.add_blueprint(vec![
        BlueprintOp::SpawnNative {
            fn_idx: spawn_button,
        },
        BlueprintOp::BindEvent {
            event_id: tap_event_id,
            captures: None,
            fn_idx: on_tap,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnNative {
            fn_idx: spawn_button,
        },
        BlueprintOp::BindEvent {
            event_id: tap_event_id,
            captures: None,
            fn_idx: on_doom,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let mount = b.add_function(
        "mount",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, blueprint),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount", mount, 0);
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);
    let root = app.spawn_root().id();
    VmRuntime::mount(&mut app.world, root, module, "mount", &[]).expect("mount");
    let root_children = app
        .world
        .get::<mirui::ui::Children>(root)
        .unwrap()
        .0
        .clone();
    register_id(&mut app.world, "probe_button", root_children[0]);
    register_id(&mut app.world, "doomed_button", root_children[1]);
    app.step();
    let button: Entity = app
        .world
        .resource::<IdMap>()
        .and_then(|ids| ids.get("probe_button"))
        .expect("button");

    let event = mirui::input::event::gesture::GestureEvent::Tap {
        x: Fixed::from_int(7),
        y: Fixed::ZERO,
        target: button,
    };
    mirui::__macro_support::dispatch_entity_gesture(&mut app.world, &event, 0).unwrap();
    mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();

    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slot = rt.find_model_slot(module, "Probe").unwrap();
    assert_eq!(
        rt.get_model_slot(slot).unwrap().fields[0].value,
        Val::i32(7)
    );
    assert_eq!(log_of(&app.world), vec![7]);

    let doomed: Entity = app
        .world
        .resource::<IdMap>()
        .and_then(|ids| ids.get("doomed_button"))
        .expect("doomed button");
    let event = mirui::input::event::gesture::GestureEvent::Tap {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target: doomed,
    };
    mirui::__macro_support::dispatch_entity_gesture(&mut app.world, &event, 0).unwrap();
    mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();
    assert_eq!(
        log_of(&app.world),
        vec![7, 1, 0],
        "VM and native commands commit in program order"
    );
    assert!(!app.world.is_alive(doomed));

    // Outside an event handler there is no event.
    let probe = b.add_function_slots(
        "probe",
        FunctionFlags::NONE,
        slots(0, 1, 0, 1),
        vec![
            Inst::new(Op::NativeCall, 0, imports.tap_x),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);
    let error = VmRuntime::call_slots(&mut app.world, module, FnId(probe), &[], &mut [Val::UNIT])
        .unwrap_err();
    assert!(matches!(
        error,
        VmError::Trap(info) if info.code == TrapCode::Native(Trap::NoEvent)
    ));
}

#[test]
fn opaque_handles_are_freed_with_their_owner() {
    let (mut b, imports) = builder();
    // fn peek(v) -> i32 { Token::new(v).value() } — the token is a temporary.
    let peek = b.add_function_slots(
        "peek",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.new_token),
            Inst::new(Op::NativeCall, 0, imports.token_value),
            Inst::op(Op::Ret),
        ],
    );
    // fn make(v) -> Token
    let make = b.add_function_slots(
        "make",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.new_token),
            Inst::op(Op::Ret),
        ],
    );
    // fn value(t: &Token) -> i32
    let value = b.add_function_slots(
        "value",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.token_value),
            Inst::op(Op::Ret),
        ],
    );
    // fn discard(t: Token) { drop(t) }
    let discard = b.add_function_slots(
        "discard",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 0, 1, 1),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::Drop, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);
    let mut out = [Val::UNIT];
    for i in 0..300 {
        VmRuntime::call_slots(&mut app.world, module, FnId(peek), &[Val::i32(i)], &mut out)
            .unwrap();
        assert_eq!(out[0], Val::i32(i));
    }
    let counts = |app: &App<_>| {
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
    };
    assert_eq!(
        counts(&app),
        (0, 1),
        "temporaries are freed and their entry reused"
    );

    VmRuntime::call_slots(&mut app.world, module, FnId(make), &[Val::i32(9)], &mut out).unwrap();
    let token = out[0];
    assert_eq!(counts(&app).0, 1, "a handle returned to the host stays");
    VmRuntime::call_slots(&mut app.world, module, FnId(value), &[token], &mut out).unwrap();
    assert_eq!(out[0], Val::i32(9));
    VmRuntime::call_slots(&mut app.world, module, FnId(discard), &[token], &mut []).unwrap();
    assert_eq!(counts(&app).0, 0);
    let error =
        VmRuntime::call_slots(&mut app.world, module, FnId(value), &[token], &mut out).unwrap_err();
    assert!(matches!(
        error,
        VmError::Trap(info) if info.code == TrapCode::Native(Trap::InvalidHandle)
    ));
}

/// A module whose model holds a `Vec<Token>`, plus garbage-producing code.
fn reload_module_bytes() -> (Rc<[u8]>, [u16; 3]) {
    let (mut b, imports) = builder();
    let vec_field = ModelFieldSchema::with_type_meta(
        ModelFieldSchema::FLAG_OBSERVED,
        false,
        ValTag::Vec as u8,
        0,
    );
    b.add_model("Store", false, &[("items", vec_field, Val::UNIT)]);
    // fn init() { STORE.items = vec![Token::new(1)] }
    let init = b.add_function_slots(
        "init",
        FunctionFlags::NONE,
        slots(0, 0, 1, 3),
        vec![
            Inst::new(Op::VecNew, 1, 1),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::NativeCall, 0, imports.new_token),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::ModelRef, 0, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::RefStore, 1, 0),
            Inst::op(Op::Ret),
        ],
    );
    // fn leak() -> u32 — an unscoped function whose vector and token nobody
    // owns: only a reload can reclaim them.
    let leak = b.add_function_slots(
        "leak",
        FunctionFlags::NONE,
        slots(0, 1, 1, 3),
        vec![
            Inst::new(Op::VecNew, 1, 1),
            Inst::new(Op::StoreSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 2),
            Inst::new(Op::NativeCall, 0, imports.new_token),
            Inst::new(Op::VecPush, 0, 1),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::VecLen, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    // fn first() -> i32 { STORE.items[0].value() }
    let first = b.add_function_slots(
        "first",
        FunctionFlags::NONE,
        slots(0, 1, 0, 2),
        vec![
            Inst::new(Op::ModelRef, 0, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::VecIndexRef, 0, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.token_value),
            Inst::op(Op::Ret),
        ],
    );
    (Rc::from(b.encode()), [init, leak, first])
}

#[test]
fn reload_reclaims_unreachable_heap_objects_and_handles() {
    let (bytes, [init, leak, first]) = reload_module_bytes();
    let mut app = App::headless(64, 64);
    app.world.insert_resource(runtime(VmLimits::default()));
    let module = VmRuntime::load_mrvm(&mut app.world, bytes.clone()).unwrap();
    VmRuntime::call_slots(&mut app.world, module, FnId(init), &[], &mut []).unwrap();
    let usage = |app: &App<_>| {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        (rt.heap_bytes_used(module), rt.native_handle_counts().0)
    };
    let settled = usage(&app);
    let reloaded = mirvm::Module::from_mrvm(bytes).unwrap();
    for _ in 0..20 {
        let mut out = [Val::UNIT];
        VmRuntime::call_slots(&mut app.world, module, FnId(leak), &[], &mut out).unwrap();
        assert_ne!(usage(&app), settled);
        VmRuntime::reload_module(&mut app.world, module, &reloaded).unwrap();
        assert_eq!(
            usage(&app),
            settled,
            "a reload frees what model state cannot reach"
        );
        VmRuntime::call_slots(&mut app.world, module, FnId(first), &[], &mut out).unwrap();
        assert_eq!(out[0], Val::i32(1), "model state survives the reload");
    }
}

#[test]
fn execution_presets_bound_shared_and_per_module_memory() {
    const SMALL: VmLimits = VmLimits::mcu_standard();
    const HOST: VmLimits = VmLimits::desktop();
    assert_eq!(VmLimits::default(), HOST);
    assert_eq!(SMALL.ram_bytes(), 20 * 1024);
    assert_eq!(HOST.ram_bytes(), 60 * 1024);
    assert_eq!(
        SMALL,
        VmLimits {
            max_call_depth: 12,
            predecode_instructions: 2048,
            value_stack_slots: 512,
            string_bytes: 8192,
            heap_bytes: 8192,
            asset_bytes: 64 * 1024,
            ..HOST
        }
    );
    let large = VmLimits {
        value_stack_slots: u32::MAX,
        string_bytes: u32::MAX,
        heap_bytes: u32::MAX,
        ..HOST
    };
    assert_eq!(
        large.ram_bytes(),
        usize::try_from(10 * u64::from(u32::MAX)).unwrap_or(usize::MAX)
    );
}

#[test]
fn tight_limits_run_a_representative_callback() {
    let limits = VmLimits {
        fuel_per_callback: 4096,
        ..VmLimits::mcu_standard()
    };

    let (mut b, imports) = builder();
    // fn work(n) -> u32: n nested calls deep, each frame 40 slots, then a
    // vector of n tokens and a log command per level.
    let level = b.add_function_slots(
        "level",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 32, 8),
        vec![
            // if n == 0 { return 0 }
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(
                Op::Cmp,
                (mirvm::num::CmpOp::Eq as u8) << 4 | mirvm::num::NumKind::I32 as u8,
                0,
            ),
            Inst::new(Op::JumpIfTrue, 0, 13),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.log),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(
                Op::Arith,
                (mirvm::num::ArithOp::Sub as u8) << 4 | mirvm::num::NumKind::I32 as u8,
                0,
            ),
            Inst::new(Op::CallN, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(
                Op::Arith,
                (mirvm::num::ArithOp::Add as u8) << 4 | mirvm::num::NumKind::U32 as u8,
                0,
            ),
            Inst::op(Op::Ret),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    assert_eq!(level, 0);
    let (mut app, module) = app_with(runtime(limits), &b);
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(
        &mut app.world,
        module,
        FnId(level),
        &[Val::i32(10)],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0], Val::u32(10));
    assert_eq!(log_of(&app.world), (1..=10).rev().collect::<Vec<_>>());
    // Deeper than the preset allows: a clean error, nothing committed.
    let error = VmRuntime::call_slots(
        &mut app.world,
        module,
        FnId(level),
        &[Val::i32(40)],
        &mut out,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        VmError::CallDepthExceeded | VmError::Trap(_)
    ));
    assert_eq!(log_of(&app.world).len(), 10);
}

/// Module for the closure tests:
/// - 0 `run(n, f) -> (sum, total)`: `total = 0`, logs -1, `repeat(n, f)` with
///   the environment `&mut total`, logs -2.
/// - 1 `body(env, i) -> i * 2`: `*env += i`, logs `i`.
/// - 2 `body_trap(env, i) -> 0`: logs `i`, traps with code 7 when `i == 1`.
/// - 3 `body_recurse(env, i) -> repeat(1, body_recurse)`.
fn closure_module(imports: &Imports, b: &mut ModuleBuilder) {
    let i32_op = |op: mirvm::num::ArithOp| {
        Inst::new(
            Op::Arith,
            (op as u8) << 4 | mirvm::num::NumKind::I32 as u8,
            0,
        )
    };
    let run = b.add_function_slots(
        "run",
        FunctionFlags::NONE,
        slots(2, 2, 3, 8),
        vec![
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::new(Op::StoreSlots, 1, 2),
            Inst::new(Op::PushSmallI32, 0, -1i16 as u16),
            Inst::new(Op::NativeCall, 0, imports.log),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::LocalRef, 0, 2),
            Inst::new(Op::NativeCall, 0, imports.repeat),
            Inst::new(Op::PushSmallI32, 0, -2i16 as u16),
            Inst::new(Op::NativeCall, 0, imports.log),
            Inst::new(Op::LoadSlots, 1, 2),
            Inst::op(Op::Ret),
        ],
    );
    let body = b.add_function_slots(
        "body",
        FunctionFlags::NONE,
        slots(2, 1, 2, 6),
        vec![
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::LoadSlots, 1, 1),
            i32_op(mirvm::num::ArithOp::Add),
            Inst::new(Op::RefStore, 1, 0),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::NativeCall, 0, imports.log),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::PushSmallI32, 0, 2),
            i32_op(mirvm::num::ArithOp::Mul),
            Inst::op(Op::Ret),
        ],
    );
    let body_trap = b.add_function_slots(
        "body_trap",
        FunctionFlags::NONE,
        slots(2, 1, 2, 4),
        vec![
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::NativeCall, 0, imports.log),
            Inst::new(Op::LoadSlots, 1, 1),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(
                Op::Cmp,
                (mirvm::num::CmpOp::Eq as u8) << 4 | mirvm::num::NumKind::I32 as u8,
                0,
            ),
            Inst::new(Op::JumpIfFalse, 0, 7),
            Inst::new(Op::Trap, 0, 7),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::op(Op::Ret),
        ],
    );
    let body_recurse = b.add_function_slots(
        "body_recurse",
        FunctionFlags::NONE,
        slots(2, 1, 2, 4),
        vec![
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::PushFn, 0, 3),
            Inst::new(Op::LoadSlots, 1, 0),
            Inst::new(Op::NativeCall, 0, imports.repeat),
            Inst::op(Op::Ret),
        ],
    );
    assert_eq!((run, body, body_trap, body_recurse), (0, 1, 2, 3));
}

fn run_closure(
    world: &mut World,
    module: ModuleId,
    n: i32,
    closure: u16,
) -> Result<[Val; 2], VmError> {
    let mut out = [Val::UNIT; 2];
    VmRuntime::call_slots(
        world,
        module,
        FnId(0),
        &[Val::i32(n), Val::fn_ref(closure)],
        &mut out,
    )?;
    Ok(out)
}

#[test]
fn native_calls_run_closures_inside_the_callback() {
    let (mut b, imports) = builder();
    closure_module(&imports, &mut b);
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);

    // Three calls back, each writing through the captured `&mut total` and
    // staging a command between the native's own commands, in program order.
    let out = run_closure(&mut app.world, module, 3, 1).unwrap();
    assert_eq!(out, [Val::i32(6), Val::i32(3)], "sum of 2i, total of i");
    assert_eq!(take_calls(), vec![Ok(0), Ok(2), Ok(4)]);
    assert_eq!(log_of(&app.world), vec![-1, 1000, 0, 1001, 1, 1002, 2, -2]);

    // A trap inside the closure stops the whole callback with that trap,
    // although the native carries on and returns normally: later calls back
    // are refused, and nothing the callback staged is committed.
    let error = run_closure(&mut app.world, module, 3, 2).unwrap_err();
    let VmError::Trap(info) = error else {
        panic!("{error:?}")
    };
    assert_eq!((info.code, info.function), (TrapCode::User(7), 2));
    assert_eq!(
        take_calls(),
        vec![Ok(0), Err(Trap::Callback), Err(Trap::Callback)]
    );
    assert_eq!(log_of(&app.world).len(), 8);

    // The runtime is intact afterwards.
    let out = run_closure(&mut app.world, module, 2, 1).unwrap();
    assert_eq!(out, [Val::i32(2), Val::i32(1)]);
    take_calls();
    assert_eq!(log_of(&app.world)[8..], [-1, 1000, 0, 1001, 1, -2]);
}

#[test]
fn closures_called_back_share_the_depth_limit_and_fuel() {
    let (mut b, imports) = builder();
    closure_module(&imports, &mut b);
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);

    // A closure that calls the native that calls it: every native re-entry
    // counts toward the call depth, so it ends in a clean error.
    let error = run_closure(&mut app.world, module, 1, 3).unwrap_err();
    assert_eq!(error, VmError::CallDepthExceeded);
    let calls = take_calls();
    assert!(!calls.is_empty() && calls.iter().all(|call| *call == Err(Trap::Callback)));
    assert!(log_of(&app.world).is_empty());

    // Closures spend the callback's fuel.
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .set_vm_limits(VmLimits {
            fuel_per_callback: 200,
            ..VmLimits::default()
        });
    let error = run_closure(&mut app.world, module, 1000, 1).unwrap_err();
    assert_eq!(error, VmError::OutOfFuel);
    // The native keeps calling; once the fuel is gone every call is refused.
    let calls = take_calls();
    let ran = calls.iter().take_while(|call| call.is_ok()).count();
    assert!(ran < 50, "{ran}");
    assert!(calls[ran..].iter().all(|call| *call == Err(Trap::Callback)));
    assert!(log_of(&app.world).is_empty());
    let out = run_closure(&mut app.world, module, 2, 1).unwrap();
    assert_eq!(out, [Val::i32(2), Val::i32(1)]);
    take_calls();
}

#[test]
fn foreign_native_calls_are_limited_in_width() {
    let limit = mirvm::format::MAX_NATIVE_CALL_SLOTS as u16;
    for (params, ok) in [(limit - 1, true), (limit, false)] {
        let (mut b, _) = builder();
        let desc = VmRt::description();
        let dep = b.add_native_dependency("vmrt", desc.version, desc.fingerprint);
        b.add_native_import(dep, local_id("repeat"), params, 1);
        let mut app = App::headless(64, 64);
        app.world.insert_resource(runtime(VmLimits::default()));
        let loaded = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode()));
        assert_eq!(loaded.is_ok(), ok, "{params}: {loaded:?}");
    }
}

/// `res!(optional T)`: the resource as an `Option`, `None` without it,
/// where the plain read traps.
#[test]
fn an_optional_resource_read_is_none_without_the_resource() {
    let callable = |optional: bool| {
        VmRt::description()
            .callables()
            .find(|(_, callable)| match callable {
                CallableRef::ResourceTryGet(_) => optional,
                CallableRef::ResourceGet(_) => !optional,
                _ => false,
            })
            .expect("a resource callable")
            .0
    };
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let desc = VmRt::description();
    let dep = b.add_native_dependency("vmrt", desc.version, desc.fingerprint);
    let try_get = b.add_native_import(dep, callable(true), 0, 2);
    let get = b.add_native_import(dep, callable(false), 0, 1);
    let optional = b.add_function_slots(
        "optional",
        FunctionFlags::NONE,
        slots(0, 2, 0, 2),
        vec![Inst::new(Op::NativeCall, 0, try_get), Inst::op(Op::Ret)],
    );
    let plain = b.add_function_slots(
        "plain",
        FunctionFlags::NONE,
        slots(0, 1, 0, 1),
        vec![Inst::new(Op::NativeCall, 0, get), Inst::op(Op::Ret)],
    );
    let (mut app, module) = app_with(runtime(VmLimits::default()), &b);
    let mut two = [Val::UNIT; 2];
    VmRuntime::call_slots(&mut app.world, module, FnId(optional), &[], &mut two).unwrap();
    assert_eq!(two[0], Val::u32(0));
    let error = VmRuntime::call_slots(&mut app.world, module, FnId(plain), &[], &mut [Val::UNIT])
        .unwrap_err();
    assert!(matches!(error, VmError::Trap(_)), "{error:?}");

    app.world.insert_resource(Speed(7));
    VmRuntime::call_slots(&mut app.world, module, FnId(optional), &[], &mut two).unwrap();
    assert_eq!(two, [Val::u32(1), Val::i32(7)]);
}

/// Calling `locale()`, `Phrase::get()`, and `Localized::fmt` inside VM `$`
/// reactive effects reborrows the active World window without panicking on
/// `with_world` re-entrancy, tracks `I18n` updates identically to native, and
/// still returns `Locale::EnUs` outside a World scope.
#[test]
fn reactive_effects_read_locale_and_phrase_without_reentrancy_panic() {
    use mirui::api::ApiType;
    use mirui::core::i18n::{I18n, Locale, Localized, Phrase, Translation, locale};
    use mirui::ui::widgets::Text;

    const LEVELS: Phrase = Phrase::new("Levels", "选关");
    const TABLE: &[Translation] = &[
        (Locale::EnUs, "greeting", "Hello"),
        (Locale::ZhCn, "greeting", "你好"),
    ];

    let mirui_desc = mirui::api::Mirui::description();
    let find_fn = |module: &str, name: &str| {
        mirui_desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::Fn { module: m, item } if m.path == module && item.name == name => {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing fn {module}::{name}"))
    };
    let find_method = |ty: &str, trait_name: Option<&str>, name: &str| {
        mirui_desc
            .callables()
            .find_map(|(id, c)| match c {
                CallableRef::Method { owner, item }
                    if matches!(owner.self_ty, mirui::api::TyRef::Named(p) if p.name == ty)
                        && owner.trait_name == trait_name
                        && item.name == name =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing method {ty}::{name}"))
    };

    let locale_id = find_fn("core::i18n", "locale");
    let phrase_new_id = find_method("Phrase", None, "new");
    let phrase_get_id = find_method("Phrase", None, "get");
    let localized_new_id = find_method("Localized", None, "new");
    let localized_fmt_id = find_method("Localized", Some("Display"), "fmt");

    // --- Native reference app ---
    let mut native = App::headless(128, 64);
    native
        .world
        .insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let nroot = native.spawn_root().id();
    native.compose(nroot, |cx| {
        mirui::ui! { Text (id: "phrase", ${ LEVELS.get() }) };
        mirui::ui! { Text (id: "loc", ${ if locale() == Locale::ZhCn { "zh" } else { "en" } }) };
        mirui::ui! { Text (id: "tkey", ${ format!("{}", Localized::new("greeting")) }) };
    });

    // --- VM app ---
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let locale_slots = <Locale as ApiType>::SLOTS as u16;
    let phrase_slots = <Phrase as ApiType>::SLOTS as u16;
    let localized_slots = <Localized as ApiType>::SLOTS as u16;
    let locale_imp = b.add_native_import(m_dep, locale_id, 0, locale_slots);
    let phrase_new_imp = b.add_native_import(m_dep, phrase_new_id, 2, phrase_slots);
    let phrase_get_imp = b.add_native_import(m_dep, phrase_get_id, phrase_slots, 1);
    let localized_new_imp = b.add_native_import(m_dep, localized_new_id, 1, localized_slots);
    let localized_fmt_imp = b.add_native_import(m_dep, localized_fmt_id, localized_slots + 4, 1);

    let s_en = b.add_str("Levels");
    let s_zh = b.add_str("选关");
    let s_loc_en = b.add_str("en");
    let s_loc_zh = b.add_str("zh");
    let s_key = b.add_str("greeting");
    let c_en = b.add_const(Val::const_str(s_en));
    let c_zh = b.add_const(Val::const_str(s_zh));
    let c_loc_en = b.add_const(Val::const_str(s_loc_en));
    let c_loc_zh = b.add_const(Val::const_str(s_loc_zh));
    let c_key = b.add_const(Val::const_str(s_key));
    let c_zh_tag = b.add_const(Val::u32(1));
    let c_space = b.add_const(Val::u32(' ' as u32));
    let c_zero = b.add_const(Val::u32(0));
    let c_none = b.add_const(Val::u32(u32::MAX));

    let apply_text_imp = mirui_apply_text_import(&mut b, m_dep);
    let spawn_text = mirui_spawn_fn(&mut b, m_dep, "Text");

    // Effect 0: `Phrase::new("Levels", "选关").get()`
    let phrase_fn = b.add_function_slots(
        "bind_phrase",
        FunctionFlags::SCOPED_STRINGS,
        slots(2, 0, 2, 5),
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_en),
            Inst::new(Op::PushConst, 0, c_zh),
            Inst::new(Op::NativeCall, 0, phrase_new_imp),
            Inst::new(Op::NativeCall, 0, phrase_get_imp),
            Inst::new(Op::NativeCall, 0, apply_text_imp),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Effect 1: `if locale() == Locale::ZhCn { "zh" } else { "en" }`
    let loc_fn = b.add_function_slots(
        "bind_locale",
        FunctionFlags::SCOPED_STRINGS,
        slots(2, 0, 2 + locale_slots, 6),
        vec![
            Inst::new(Op::NativeCall, 0, locale_imp), // 0: pushes [tag, payload]
            Inst::new(Op::StoreSlots, locale_slots as u8, 2), // 1: local[2] = tag
            Inst::new(Op::LoadLocal, 0, 0),           // 2: entity
            Inst::new(Op::LoadLocal, 2, 0),           // 3: tag
            Inst::new(Op::PushConst, 0, c_zh_tag),    // 4: 1 (ZhCn)
            Inst::new(Op::Cmp, (CmpOp::Eq as u8) << 4 | NumKind::U32 as u8, 0), // 5
            Inst::new(Op::JumpIfFalse, 0, 9),         // 6 -> pc 9 ("en")
            Inst::new(Op::PushConst, 0, c_loc_zh),    // 7
            Inst::new(Op::Jump, 0, 10),               // 8 -> pc 10
            Inst::new(Op::PushConst, 0, c_loc_en),    // 9
            Inst::new(Op::NativeCall, 0, apply_text_imp), // 10
            Inst::op(Op::Pop),                        // 11
            Inst::op(Op::Ret),                        // 12
        ],
    );

    // Effect 2: `format!("{}", Localized::new("greeting"))` via Display::fmt
    let tkey_fn = b.add_function_slots(
        "bind_tkey",
        FunctionFlags::SCOPED_STRINGS,
        slots(2, 0, 2, 9),
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_key),
            Inst::new(Op::NativeCall, 0, localized_new_imp),
            Inst::new(Op::PushConst, 0, c_space),
            Inst::new(Op::PushConst, 0, c_zero),
            Inst::new(Op::PushConst, 0, c_none),
            Inst::new(Op::PushConst, 0, c_none),
            Inst::new(Op::NativeCall, 0, localized_fmt_imp),
            Inst::new(Op::NativeCall, 0, apply_text_imp),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // Direct probe outside any World scope: `locale()`
    let probe_locale = b.add_function_slots(
        "probe_locale",
        FunctionFlags::NONE,
        slots(0, locale_slots, 0, locale_slots),
        vec![Inst::new(Op::NativeCall, 0, locale_imp), Inst::op(Op::Ret)],
    );

    let bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::BindNativeProp {
            fn_idx: phrase_fn,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::BindNativeProp {
            fn_idx: loc_fn,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::BindNativeProp {
            fn_idx: tkey_fn,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let mount_fn = b.add_function(
        "mount",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount", mount_fn, 0);

    let mut vm = App::headless(128, 64);
    vm.world
        .insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    vm.world.insert_resource(VmRuntime::new());
    let vroot = vm.spawn_root().id();
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(b.encode())).expect("load");
    VmRuntime::mount(&mut vm.world, vroot, mod_id, "mount", &[]).expect("mount");
    let vchildren = vm
        .world
        .get::<mirui::ui::Children>(vroot)
        .unwrap()
        .0
        .clone();
    register_id(&mut vm.world, "phrase", vchildren[0]);
    register_id(&mut vm.world, "loc", vchildren[1]);
    register_id(&mut vm.world, "tkey", vchildren[2]);

    let texts = |app: &App<_>| -> [String; 3] {
        let i18n = app.world.resource::<I18n>();
        let ids = app.world.resource::<IdMap>().expect("IdMap");
        ["phrase", "loc", "tkey"].map(|name| {
            let e = ids.get(name).unwrap_or_else(|| panic!("missing {name}"));
            app.world
                .get::<Text>(e)
                .expect("Text")
                .resolve(i18n)
                .into_owned()
        })
    };

    // Initial mount matches native.
    assert_eq!(texts(&native), ["Levels", "en", "Hello"]);
    assert_eq!(texts(&vm), texts(&native));

    // Switch locale to ZhCn: all three reactive bindings update identically.
    native
        .world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    vm.world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    native.render_dirty().unwrap();
    vm.render_dirty().unwrap();
    assert_eq!(texts(&native), ["选关", "zh", "你好"]);
    assert_eq!(texts(&vm), texts(&native));

    // Outside a World scope, `locale()` still falls back to `Locale::EnUs`
    // (tag 0), matching native `mirui::core::i18n::locale()`.
    assert_eq!(locale(), Locale::EnUs);
    let mut loc_out = [Val::UNIT; 2];
    VmRuntime::call_slots(
        &mut vm.world,
        mod_id,
        FnId(probe_locale),
        &[],
        &mut loc_out[..usize::from(locale_slots)],
    )
    .expect("probe_locale");
    assert_eq!(loc_out[0], Val::u32(0));

    // Dynamic translation overlay updates `Localized` binding on both.
    native
        .world
        .resource_mut::<I18n>()
        .unwrap()
        .register_layer([(Locale::ZhCn, "greeting", "欢迎")]);
    vm.world
        .resource_mut::<I18n>()
        .unwrap()
        .register_layer([(Locale::ZhCn, "greeting", "欢迎")]);
    native.render_dirty().unwrap();
    vm.render_dirty().unwrap();
    assert_eq!(texts(&native), ["选关", "zh", "欢迎"]);
    assert_eq!(texts(&vm), texts(&native));

    // Switch back to EnUs.
    native
        .world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::EnUs);
    vm.world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::EnUs);
    native.render_dirty().unwrap();
    vm.render_dirty().unwrap();
    assert_eq!(texts(&native), ["Levels", "en", "Hello"]);
    assert_eq!(texts(&vm), texts(&native));
}

/// `LazyList` `on CreateCell` bound via its described `EventBind` callable
/// delivers a live reactive `ListItem` handle: scrolling reuses the retained
/// cell pool and updates cell bindings reading `item.index()` / `item.id()`,
/// matching native `LazyList` cell counts and text contents.
#[test]
fn described_create_cell_rebinds_live_list_item_across_scroll() {
    use mirui::api::ApiType;
    use mirui::core::model::ModelItemId;
    use mirui::input::event::scroll::{ScrollDragState, ScrollMotion, ScrollOffset};
    use mirui::ui;
    use mirui::ui::Children;
    use mirui::ui::widgets::Text;
    use mirui_schema::prop::PropId;
    use mirvm::format::ModuleEventSchema;

    let mirui_desc = mirui::api::Mirui::description();
    let create_cell_payload_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::EventPayload(e) if e.name == "CreateCell" => Some(id),
            _ => None,
        })
        .expect("CreateCell EventPayload");
    let create_cell_bind_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::EventBind(e) if e.name == "CreateCell" => Some(id),
            _ => None,
        })
        .expect("CreateCell EventBind");
    let item_index_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::ModelMethod { model, item }
                if model.name == "ListItem" && item.name == "index" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("ListItem::index");
    let item_id_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::ModelMethod { model, item }
                if model.name == "ListItem" && item.name == "id" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("ListItem::id");

    // --- Native reference app ---
    let mut native = App::headless(120, 60);
    let nroot = native.spawn_root().id();
    native.compose(nroot, |cx| {
        mirui::ui! {
            LazyList (
                id: "list",
                width: 120,
                height: 60,
                items: 10_u32,
                item_extent: 20,
            ) on CreateCell(|ev| {
                let item = ev.item.clone();
                ui! {
                    Text (width: 120, height: 20, ${ format!("row {}", item.index()) })
                }
            })
        };
    });

    // --- VM app ---
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let payload_imp = b.add_native_import(m_dep, create_cell_payload_id, 0, 1);
    let bind_imp = b.add_native_import(m_dep, create_cell_bind_id, 1, 0);
    let index_imp = b.add_native_import(m_dep, item_index_id, 1, 1);
    let opt_id_slots = <Option<ModelItemId> as ApiType>::SLOTS as u16;
    let id_imp = b.add_native_import(m_dep, item_id_id, 1, opt_id_slots);
    let apply_text_imp = mirui_apply_text_import(&mut b, m_dep);
    let spawn_text = mirui_spawn_fn(&mut b, m_dep, "Text");
    let spawn_lazy_list = mirui_spawn_fn(&mut b, m_dep, "LazyList");
    let lang_dep = b.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
    let u32_to_str = b.add_native_import(
        lang_dep,
        mirvm::lang::intrinsic_id("u32::to_string").unwrap(),
        1,
        1,
    );

    let s_prefix = b.add_str("row ");
    let c_prefix = b.add_const(Val::const_str(s_prefix));
    let w120 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(120)));
    let h60 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(60)));
    let h20 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(20)));
    let c_items = b.add_const(Val::u32(10));
    let c_extent = b.add_const(Val::fixed(Fixed::from_int(20)));

    let c_zero = b.add_const(Val::u32(0));
    let bind_cell_text = b.add_function_slots(
        "bind_cell_text",
        FunctionFlags::SCOPED_STRINGS,
        slots(2, 0, opt_id_slots + 2, 8),
        vec![
            Inst::new(Op::LoadComposeArg, 0, 0),  // 0: item handle
            Inst::new(Op::NativeCall, 0, id_imp), // 1: Option<ModelItemId>
            Inst::new(Op::StoreSlots, opt_id_slots as u8, 2), // 2: local[2] = tag
            Inst::new(Op::LoadLocal, 2, 0),       // 3: tag
            Inst::new(Op::PushConst, 0, c_zero),  // 4: u32(0)
            Inst::new(Op::Cmp, (CmpOp::Eq as u8) << 4 | NumKind::U32 as u8, 0), // 5: tag == 0 (None)
            Inst::new(Op::JumpIfFalse, 0, 18),                                  // 6 -> trap
            Inst::new(Op::LoadLocal, 0, 0),                                     // 7: entity
            Inst::new(Op::PushConst, 0, c_prefix),                              // 8: "row "
            Inst::op(Op::StrNew),                // 9: s = String::from("row ")
            Inst::op(Op::Dup),                   // 10: [entity, s, s]
            Inst::new(Op::LoadComposeArg, 0, 0), // 11: item handle
            Inst::new(Op::NativeCall, 0, index_imp), // 12: index: u32
            Inst::new(Op::NativeCall, 0, u32_to_str), // 13: String(index)
            Inst::op(Op::StrPush),               // 14: [entity, s]
            Inst::new(Op::NativeCall, 0, apply_text_imp), // 15
            Inst::op(Op::Pop),                   // 16
            Inst::op(Op::Ret),                   // 17
            Inst::new(Op::Trap, 0, 99),          // 18: unexpected Some(id)
        ],
    );

    let cell_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w120,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h20,
        },
        BlueprintOp::BindNativeProp {
            fn_idx: bind_cell_text,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    let create_cell_fn = b.add_function_slots(
        "create_cell",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 2, 4),
        vec![
            Inst::new(Op::NativeCall, 0, payload_imp), // 0: ListItem handle
            Inst::new(Op::StoreLocal, 1, 0),           // 1: local[1] = item handle
            Inst::new(Op::LoadLocal, 0, 0),            // 2: parent entity
            Inst::new(Op::MountBlueprint, 1, cell_bp), // 3: forward local[1] as compose_arg[0]
            Inst::op(Op::Ret),                         // 4: return cell entity
        ],
    );

    let root_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative {
            fn_idx: spawn_lazy_list,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w120,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h60,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::LazyListItems as u16,
            const_idx: c_items,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::LazyListExtent as u16,
            const_idx: c_extent,
        },
        BlueprintOp::BindEvent {
            event_id: ModuleEventSchema::NATIVE_BIND_BASE + bind_imp,
            fn_idx: create_cell_fn,
            captures: None,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    let mount_fn = b.add_function(
        "mount",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, root_bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount", mount_fn, 0);

    let mut vm = App::headless(120, 60);
    vm.world.insert_resource(VmRuntime::new());
    let vroot = vm.spawn_root().id();
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(b.encode())).expect("load");
    assert!(vm.world.resource::<ScrollDragState>().is_none());
    VmRuntime::mount(&mut vm.world, vroot, mod_id, "mount", &[]).expect("mount");
    for app in [&native, &vm] {
        assert!(app.world.resource::<ScrollDragState>().is_some());
        assert!(app.world.resource::<ScrollMotion>().is_some());
    }
    let vlist = vm.world.get::<Children>(vroot).unwrap().0[0];
    register_id(&mut vm.world, "list", vlist);

    let cell_texts = |app: &App<_>| -> Vec<String> {
        let list = app.world.resource::<IdMap>().unwrap().get("list").unwrap();
        let mut out: Vec<String> = app
            .world
            .get::<Children>(list)
            .map_or(&[][..], |c| &c.0)
            .iter()
            .filter_map(|&e| {
                (!app.world.has::<mirui::ui::Hidden>(e))
                    .then(|| {
                        app.world
                            .get::<Text>(e)
                            .map(|t| t.resolve(None).into_owned())
                    })
                    .flatten()
            })
            .collect();
        out.sort();
        out
    };
    let pool_len = |app: &App<_>| -> usize {
        let list = app.world.resource::<IdMap>().unwrap().get("list").unwrap();
        app.world.get::<Children>(list).map_or(0, |c| c.0.len())
    };

    native.render_dirty().unwrap();
    vm.render_dirty().unwrap();
    let initial_pool = pool_len(&native);
    assert!(initial_pool > 0 && initial_pool < 10, "pool={initial_pool}");
    assert_eq!(pool_len(&vm), initial_pool);
    assert_eq!(cell_texts(&vm), cell_texts(&native));
    assert!(cell_texts(&vm).contains(&"row 0".to_string()));

    // Scroll down by 100px (rows 5..8): physical pool is reused (not rebuilt),
    // and live `ListItem` handles rebind so cell texts update identically.
    for app in [&mut native, &mut vm] {
        let list = app.world.resource::<IdMap>().unwrap().get("list").unwrap();
        app.world.get_mut::<ScrollOffset>(list).unwrap().y = Fixed::from_int(100);
        app.world.invalidate(list);
        app.render_dirty().unwrap();
    }
    assert_eq!(pool_len(&vm), pool_len(&native));
    assert!(pool_len(&vm) < 10, "retained cells reused across scroll");
    assert_eq!(cell_texts(&vm), cell_texts(&native));
    assert!(cell_texts(&vm).contains(&"row 5".to_string()));
    assert!(!cell_texts(&vm).contains(&"row 0".to_string()));
}

/// `NavigationStack` + described `NavigationPath<R>` in VM matches native
/// `push` / `pop` / `clear`, retained page construction via `CreatePage`, and
/// reactive observation of `len()` / `is_empty()` / `top()`.
#[test]
fn navigation_stack_with_described_path_matches_native_push_pop_clear() {
    use mirui::api::{ApiType, DynValue};
    use mirui::ui;
    use mirui::ui::widgets::{NavigationError, NavigationPath, Text};
    use mirui::ui::{Children, Hidden};
    use mirui_schema::prop::PropId;

    let mirui_desc = mirui::api::Mirui::description();
    let find = |pred: &dyn Fn(CallableRef) -> bool| -> u16 {
        mirui_desc
            .callables()
            .find_map(|(id, c)| pred(c).then_some(id))
            .expect("callable")
    };
    let path_ctor_id = find(
        &|c| matches!(c, CallableRef::ModelNew { model, item } if model.name == "NavigationPath" && item.name == "with_capacity"),
    );
    let path_adopt_id =
        find(&|c| matches!(c, CallableRef::ModelAdopt(model) if model.name == "NavigationPath"));
    let path_len_id = find(
        &|c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "NavigationPath" && item.name == "len"),
    );
    let path_top_id = find(
        &|c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "NavigationPath" && item.name == "top"),
    );
    let path_push_id = find(
        &|c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "NavigationPath" && item.name == "push"),
    );
    let path_pop_id = find(
        &|c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "NavigationPath" && item.name == "pop"),
    );
    let path_clear_id = find(
        &|c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "NavigationPath" && item.name == "clear"),
    );
    let set_stack_path_id = find(
        &|c| matches!(c, CallableRef::Fn { module, item } if module.path == "ui::widgets" && item.name == "set_stack_path"),
    );

    // --- Native reference app ---
    let mut native = App::headless(120, 60);
    native
        .with_widget(mirui::ui::widgets::navigation::view::<u32>())
        .with_default_systems();
    let nroot = native.spawn_root().id();
    let npath = native
        .add_model(NavigationPath::<u32>::with_capacity(3))
        .finish();
    let npath_ui = npath.clone();
    native.compose(nroot, |cx| {
        let header_path = npath_ui.clone();
        ui! {
            Text (id: "status", ${
                match header_path.top() {
                    Some(r) => format!("{}:{}", header_path.len(), r),
                    None => format!("{}:root", header_path.len()),
                }
            })
        };
        ui! {
            NavigationStack (id: "stack", width: 120, height: 40, path: npath_ui.clone()) {
                Text (width: 120, height: 40, "root")
            } on CreatePage(|ev| {
                let r = *ev.route();
                ui! { Text (width: 120, height: 40, format!("page {r}")) }
            })
        };
    });

    // --- VM app ---
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let route_slots = <DynValue<0> as ApiType>::SLOTS as u16;
    let opt_route_slots = <Option<DynValue<0>> as ApiType>::SLOTS as u16;
    let res_slots = <Result<(), NavigationError> as ApiType>::SLOTS as u16;

    let ctor_imp = b.add_native_import(m_dep, path_ctor_id, 1, 1);
    let adopt_imp = b.add_native_import(m_dep, path_adopt_id, 1, 1);
    let len_imp = b.add_native_import(m_dep, path_len_id, 1, 1);
    let top_imp = b.add_native_import(m_dep, path_top_id, 1, opt_route_slots);
    let push_imp = b.add_native_import(m_dep, path_push_id, 1 + route_slots, res_slots);
    let pop_imp = b.add_native_import(m_dep, path_pop_id, 1, res_slots);
    let clear_imp = b.add_native_import(m_dep, path_clear_id, 1, res_slots);
    let set_path_imp = b.add_native_import(m_dep, set_stack_path_id, 3, 0);
    let apply_text_imp = mirui_apply_text_import(&mut b, m_dep);
    let spawn_text = mirui_spawn_fn(&mut b, m_dep, "Text");
    let spawn_nav_stack = mirui_spawn_fn(&mut b, m_dep, "NavigationStack");
    let lang_dep = b.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
    let u32_to_str = b.add_native_import(
        lang_dep,
        mirvm::lang::intrinsic_id("u32::to_string").unwrap(),
        1,
        1,
    );

    let s_root = b.add_str("root");
    let s_page = b.add_str("page ");
    let s_colon = b.add_str(":");
    let s_colon_root = b.add_str(":root");
    let c_root = b.add_const(Val::const_str(s_root));
    let c_page = b.add_const(Val::const_str(s_page));
    let c_colon = b.add_const(Val::const_str(s_colon));
    let c_colon_root = b.add_const(Val::const_str(s_colon_root));
    let c_cap = b.add_const(Val::u32(3));
    let c_some = b.add_const(Val::u32(1));
    let c_zero = b.add_const(Val::u32(0));
    let c_pad = b.add_const(Val::from_bits(0));
    let w120 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(120)));
    let h40 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(40)));

    // Store the adopted NavigationPath handle in module model slot 0, field 0.
    let _nav_model = b.add_model("Nav", true, &[("path", 0, Val::UNIT)]);

    // fn init_path(): creates NavigationPath::with_capacity(3), adopts it, stores in model field 0.
    let init_path = b.add_function_slots(
        "init_path",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 1, 4),
        vec![
            Inst::new(Op::PushConst, 0, c_cap),
            Inst::new(Op::NativeCall, 0, ctor_imp),
            Inst::new(Op::NativeCall, 0, adopt_imp),
            Inst::new(Op::ModelStoreField, 0, 0),
            Inst::new(Op::ModelCommit, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    // fn push_route(r: u32) -> u32 (0 = Ok, 1 = Err)
    let mut push_code = vec![
        Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
        Inst::new(Op::LoadLocal, 0, 0),
    ];
    for _ in 1..route_slots {
        push_code.push(Inst::new(Op::PushConst, 0, c_pad));
    }
    push_code.push(Inst::new(Op::NativeCall, 0, push_imp));
    push_code.push(Inst::new(Op::StoreSlots, res_slots as u8, 1));
    push_code.push(Inst::new(Op::LoadLocal, 1, 0));
    push_code.push(Inst::op(Op::Ret));
    let push_fn = b.add_function_slots(
        "push_route",
        FunctionFlags::NONE,
        slots(1, 1, 1 + res_slots, 2 + route_slots),
        push_code,
    );

    // fn pop_route() -> u32
    let pop_fn = b.add_function_slots(
        "pop_route",
        FunctionFlags::NONE,
        slots(0, 1, res_slots, 4),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::NativeCall, 0, pop_imp),
            Inst::new(Op::StoreSlots, res_slots as u8, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    // fn clear_route() -> u32
    let clear_fn = b.add_function_slots(
        "clear_route",
        FunctionFlags::NONE,
        slots(0, 1, res_slots, 4),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::NativeCall, 0, clear_imp),
            Inst::new(Op::StoreSlots, res_slots as u8, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::Ret),
        ],
    );

    // Reactive status text: reads `path.top()` and `path.len()`.
    let len_slot = (2 + opt_route_slots) as u8;
    let status_fn = b.add_function_slots(
        "bind_status",
        FunctionFlags::SCOPED_STRINGS,
        slots(2, 0, opt_route_slots + 3, opt_route_slots + 6),
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0), // 0: handle
            Inst::new(Op::NativeCall, 0, top_imp),        // 1: [tag, r0..r7]
            Inst::new(Op::StoreSlots, opt_route_slots as u8, 2), // 2: local[2]=tag, local[3]=r0
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0), // 3: handle
            Inst::new(Op::NativeCall, 0, len_imp),        // 4: len
            Inst::new(Op::StoreLocal, len_slot, 0),       // 5: local[len_slot]=len
            Inst::new(Op::LoadLocal, 0, 0),               // 6: entity
            Inst::new(Op::LoadLocal, len_slot, 0),        // 7: len
            Inst::new(Op::NativeCall, 0, u32_to_str),     // 8: s = String(len)
            Inst::new(Op::LoadLocal, 2, 0),               // 9: tag
            Inst::new(Op::PushConst, 0, c_zero),          // 10: 0 (None)
            Inst::new(Op::Cmp, (CmpOp::Eq as u8) << 4 | NumKind::U32 as u8, 0), // 11
            Inst::new(Op::JumpIfFalse, 0, 17),            // 12 -> pc 17 (Some)
            Inst::op(Op::Dup),                            // 13: [entity, s, s]
            Inst::new(Op::PushConst, 0, c_colon_root),    // 14: ":root"
            Inst::op(Op::StrPush),                        // 15: [entity, s]
            Inst::new(Op::Jump, 0, 24),                   // 16 -> pc 24
            Inst::op(Op::Dup),                            // 17: [entity, s, s]
            Inst::new(Op::PushConst, 0, c_colon),         // 18: ":"
            Inst::op(Op::StrPush),                        // 19: [entity, s]
            Inst::op(Op::Dup),                            // 20: [entity, s, s]
            Inst::new(Op::LoadLocal, 3, 0),               // 21: r0
            Inst::new(Op::NativeCall, 0, u32_to_str),     // 22: String(r0)
            Inst::op(Op::StrPush),                        // 23: [entity, s]
            Inst::new(Op::NativeCall, 0, apply_text_imp), // 24
            Inst::op(Op::Pop),                            // 25
            Inst::op(Op::Ret),                            // 26
        ],
    );

    // Static native prop setter on NavigationStack: `set_stack_path(widget, Some(path))`.
    let bind_path_fn = b.add_function_slots(
        "bind_stack_path",
        FunctionFlags::NONE,
        slots(1, 0, 1, 4),
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_some),
            Inst::new(Op::ModelLoadFieldUntracked, 0, 0),
            Inst::new(Op::NativeCall, 0, set_path_imp),
            Inst::op(Op::Ret),
        ],
    );

    let page_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w120,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h40,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    // `CreatePage` handler: `fn(parent: Entity) -> Entity`.
    let create_page_fn = b.add_function_slots(
        "create_page",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 1, 2, 6),
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, page_bp),
            Inst::op(Op::Dup),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::new(Op::PushConst, 0, c_page),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::LoadEventField, 0, 0),
            Inst::new(Op::NativeCall, 0, u32_to_str),
            Inst::op(Op::StrPush),
            Inst::new(Op::NativeCall, 0, apply_text_imp),
            Inst::op(Op::Pop),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::op(Op::Ret),
        ],
    );

    let root_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::BindNativeProp {
            fn_idx: status_fn,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnNative {
            fn_idx: spawn_nav_stack,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w120,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h40,
        },
        BlueprintOp::SetNativeProp {
            fn_idx: bind_path_fn,
        },
        BlueprintOp::BindEvent {
            event_id: EventId::CreatePage as u16,
            fn_idx: create_page_fn,
            captures: None,
        },
        // Root page child:
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w120,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h40,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextContent as u16,
            const_idx: c_root,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    let mount_fn = b.add_function(
        "mount",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, root_bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount", mount_fn, 0);

    let mut vm = App::headless(120, 60);
    vm.with_widget(mirui::ui::widgets::navigation::view::<DynValue<0>>())
        .with_default_systems();
    vm.world.insert_resource(VmRuntime::new());
    let vroot = vm.spawn_root().id();
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(b.encode())).expect("load");
    VmRuntime::call_slots(&mut vm.world, mod_id, FnId(init_path), &[], &mut []).expect("init_path");
    VmRuntime::mount(&mut vm.world, vroot, mod_id, "mount", &[]).expect("mount");
    let vchildren = vm.world.get::<Children>(vroot).unwrap().0.clone();
    register_id(&mut vm.world, "status", vchildren[0]);
    register_id(&mut vm.world, "stack", vchildren[1]);

    let snapshot = |app: &mut App<_>| -> (String, Vec<String>) {
        app.step();
        app.render_dirty().unwrap();
        let ids = app.world.resource::<IdMap>().unwrap();
        let status = app
            .world
            .get::<Text>(ids.get("status").unwrap())
            .unwrap()
            .resolve(None)
            .into_owned();
        let stack = ids.get("stack").unwrap();
        let mut visible = Vec::new();
        let mut walk = vec![stack];
        while let Some(e) = walk.pop() {
            if e != stack && app.world.has::<Hidden>(e) {
                continue;
            }
            if let Some(t) = app.world.get::<Text>(e) {
                visible.push(t.resolve(None).into_owned());
            }
            if let Some(children) = app.world.get::<Children>(e) {
                walk.extend(children.0.iter().rev());
            }
        }
        (status, visible)
    };

    // Initial: root page.
    let s0 = snapshot(&mut native);
    assert_eq!(s0, ("0:root".into(), vec!["root".into()]));
    assert_eq!(snapshot(&mut vm), s0);

    // Push 10.
    npath.push(10).unwrap();
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(
        &mut vm.world,
        mod_id,
        FnId(push_fn),
        &[Val::u32(10)],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0], Val::u32(0));
    let s1 = snapshot(&mut native);
    assert_eq!(s1, ("1:10".into(), vec!["page 10".into()]));
    assert_eq!(snapshot(&mut vm), s1);

    // Push 20.
    npath.push(20).unwrap();
    VmRuntime::call_slots(
        &mut vm.world,
        mod_id,
        FnId(push_fn),
        &[Val::u32(20)],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0], Val::u32(0));
    let s2 = snapshot(&mut native);
    assert_eq!(s2, ("2:20".into(), vec!["page 20".into()]));
    assert_eq!(snapshot(&mut vm), s2);

    // Pop -> back to retained page 10.
    npath.pop().unwrap();
    VmRuntime::call_slots(&mut vm.world, mod_id, FnId(pop_fn), &[], &mut out).unwrap();
    assert_eq!(out[0], Val::u32(0));
    let s3 = snapshot(&mut native);
    assert_eq!(s3, ("1:10".into(), vec!["page 10".into()]));
    assert_eq!(snapshot(&mut vm), s3);

    // Clear -> back to root.
    npath.clear().unwrap();
    VmRuntime::call_slots(&mut vm.world, mod_id, FnId(clear_fn), &[], &mut out).unwrap();
    assert_eq!(out[0], Val::u32(0));
    let s4 = snapshot(&mut native);
    assert_eq!(s4, ("0:root".into(), vec!["root".into()]));
    assert_eq!(snapshot(&mut vm), s4);
}

#[test]
fn cow_str_owns_module_literals_without_leaking_and_borrows_native_statics() {
    use std::borrow::Cow;

    const MODULE_LIT: &str = "__module_cow_lit_no_leak__";

    mod ext {
        use std::borrow::Cow;
        use std::cell::RefCell;

        pub static NATIVE_TEXT: &str = "__native_static_cow_probe__";

        thread_local! {
            pub static SEEN: RefCell<Vec<Cow<'static, str>>> = const { RefCell::new(Vec::new()) };
        }

        #[mirui::native(namespace = "cowstr_test", path = "")]
        pub fn take_cow(text: Cow<'static, str>) -> u32 {
            let len = text.len() as u32;
            SEEN.with(|seen| seen.borrow_mut().push(text));
            len
        }

        #[mirui::native(namespace = "cowstr_test", path = "")]
        pub fn give_native_cow() -> Cow<'static, str> {
            Cow::Borrowed(NATIVE_TEXT)
        }

        mirui::native_manifest! {
            pub CowStrTest;
            namespace = "cowstr_test";
            version = 1;
            fns: [take_cow, give_native_cow];
        }
    }

    ext::SEEN.with(|seen| seen.borrow_mut().clear());
    let desc = ext::CowStrTest::description();
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency("cowstr_test", 1, desc.fingerprint);
    let take_cow = b.add_native_import(dep, 0, 1, 1);
    let give_native_cow = b.add_native_import(dep, 1, 0, 1);
    let lit = b.add_str(MODULE_LIT);
    let lit_const = b.add_const(Val::const_str(lit));

    let probe = b.add_function_slots(
        "probe",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 2, 0, 4),
        vec![
            Inst::new(Op::PushConst, 0, lit_const),
            Inst::new(Op::NativeCall, 0, take_cow),
            Inst::new(Op::NativeCall, 0, give_native_cow),
            Inst::new(Op::NativeCall, 0, take_cow),
            Inst::op(Op::Ret),
        ],
    );

    let mut app = App::headless(16, 16);
    app.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext::CowStrTest>()
            .unwrap(),
    );
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).unwrap();
    let mut out = [Val::UNIT; 2];
    VmRuntime::call_slots(&mut app.world, id, FnId(probe), &[], &mut out).unwrap();
    assert_eq!(out[0].as_u32().unwrap(), MODULE_LIT.len() as u32);
    assert_eq!(out[1].as_u32().unwrap(), ext::NATIVE_TEXT.len() as u32);

    assert!(
        !VmRuntime::has_interned_static_str(MODULE_LIT),
        "module literal passed to Cow<'static, str> must not enter the static string interner"
    );
    assert!(
        !VmRuntime::has_interned_static_str(ext::NATIVE_TEXT),
        "native &'static str already has static lifetime and must not be re-interned"
    );

    ext::SEEN.with(|seen| {
        let seen = seen.borrow();
        assert_eq!(seen.len(), 2);
        match &seen[0] {
            Cow::Owned(s) => assert_eq!(s, MODULE_LIT),
            Cow::Borrowed(_) => panic!("module literal should cross as Cow::Owned"),
        }
        match &seen[1] {
            Cow::Borrowed(s) => {
                assert_eq!(*s, ext::NATIVE_TEXT);
                assert!(core::ptr::eq(*s, ext::NATIVE_TEXT));
            }
            Cow::Owned(_) => panic!("native &'static str should cross back as Cow::Borrowed"),
        }
    });
}

#[test]
fn static_str_and_slice_interners_dedup_across_runtimes() {
    use mirui::types::Fixed;

    const UNIQUE_STR: &str = "__global_intern_dedup_str_probe__";

    mod ext {
        use mirui::types::Fixed;
        use std::cell::RefCell;

        thread_local! {
            pub static STRS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
            pub static SLICES: RefCell<Vec<&'static [Fixed]>> = const { RefCell::new(Vec::new()) };
        }

        #[mirui::native(namespace = "dedup_test", path = "")]
        pub fn keep_str(s: &'static str) -> u32 {
            STRS.with(|v| v.borrow_mut().push(s));
            s.len() as u32
        }

        #[mirui::native(namespace = "dedup_test", path = "")]
        pub fn keep_slice(s: &'static [Fixed]) -> u32 {
            SLICES.with(|v| v.borrow_mut().push(s));
            s.len() as u32
        }

        mirui::native_manifest! {
            pub DedupTest;
            namespace = "dedup_test";
            version = 1;
            fns: [keep_str, keep_slice];
        }
    }

    ext::STRS.with(|v| v.borrow_mut().clear());
    ext::SLICES.with(|v| v.borrow_mut().clear());

    let desc = ext::DedupTest::description();
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency("dedup_test", 1, desc.fingerprint);
    let keep_str = b.add_native_import(dep, 0, 1, 1);
    let keep_slice = b.add_native_import(dep, 1, 2, 1);
    let s_idx = b.add_str(UNIQUE_STR);
    let s_const = b.add_const(Val::const_str(s_idx));
    let table = b.add_const_data(&[
        Val::fixed(Fixed::from_int(17)),
        Val::fixed(Fixed::from_int(29)),
        Val::fixed(Fixed::from_int(43)),
    ]);
    let probe = b.add_function_slots(
        "probe",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 2, 0, 4),
        vec![
            Inst::new(Op::PushConst, 0, s_const),
            Inst::new(Op::NativeCall, 0, keep_str),
            Inst::new(Op::ConstRef, 0, table),
            Inst::new(Op::PushSmallI32, 0, 3),
            Inst::new(Op::NativeCall, 0, keep_slice),
            Inst::op(Op::Ret),
        ],
    );
    let bytes: Rc<[u8]> = Rc::from(b.encode());

    // Run in two completely independent App / VmRuntime instances, dropping the
    // first before constructing the second.
    for _ in 0..2 {
        let mut app = App::headless(16, 16);
        app.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext::DedupTest>()
                .unwrap(),
        );
        let id = VmRuntime::load_mrvm(&mut app.world, Rc::clone(&bytes)).unwrap();
        let mut out = [Val::UNIT; 2];
        VmRuntime::call_slots(&mut app.world, id, FnId(probe), &[], &mut out).unwrap();
        assert_eq!(out[0].as_u32().unwrap(), UNIQUE_STR.len() as u32);
        assert_eq!(out[1].as_u32().unwrap(), 3);
    }

    assert!(VmRuntime::has_interned_static_str(UNIQUE_STR));
    ext::STRS.with(|v| {
        let v = v.borrow();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], UNIQUE_STR);
        assert!(
            core::ptr::eq(v[0], v[1]),
            "recreating VmRuntime must reuse the interned &'static str pointer"
        );
    });
    ext::SLICES.with(|v| {
        let v = v.borrow();
        assert_eq!(v.len(), 2);
        assert_eq!(
            v[0],
            &[
                Fixed::from_int(17),
                Fixed::from_int(29),
                Fixed::from_int(43)
            ]
        );
        assert!(
            core::ptr::eq(v[0].as_ptr(), v[1].as_ptr()) && v[0].len() == v[1].len(),
            "recreating VmRuntime must reuse the interned &'static [T] pointer"
        );
    });
}

/// `Key` and `TextCommitted` bound through their described `EventBind`
/// callables match native `ui!` for consumable vs fallback propagation across
/// focused child -> parent -> App fallback listener, and `SizeChanged`
/// (`LayoutNotification`) delivers initial and resized dimensions like native.
#[test]
fn described_key_text_committed_and_size_changed_match_native() {
    use mirui::api::ApiType;
    use mirui::input::event::contract::Event;
    use mirui::input::event::dispatch_input;
    use mirui::input::event::focus::FocusState;
    use mirui::input::event::input::{InputEvent, Key, TextCommitted};
    use mirui::input::event::layout::SizeChanged;
    use mirui::types::{Dimension, Fixed};
    use mirui::ui::{IdMap, Style, WidgetRoot};
    use mirui_schema::prop::PropId;
    use mirvm::format::{ModuleEventSchema, Op};
    use mirvm::num::{CmpOp, NumKind};

    let mirui_desc = mirui::api::Mirui::description();
    let find_callable = |pred: &dyn Fn(CallableRef) -> bool| {
        mirui_desc
            .callables()
            .find_map(|(id, c)| pred(c).then_some(id))
            .expect("callable")
    };
    let key_payload_id =
        find_callable(&|c| matches!(c, CallableRef::EventPayload(e) if e.name == "Key"));
    let key_bind_id = find_callable(&|c| matches!(c, CallableRef::EventBind(e) if e.name == "Key"));
    let tc_payload_id =
        find_callable(&|c| matches!(c, CallableRef::EventPayload(e) if e.name == "TextCommitted"));
    let tc_bind_id =
        find_callable(&|c| matches!(c, CallableRef::EventBind(e) if e.name == "TextCommitted"));
    let tc_text_id = find_callable(&|c| {
        matches!(
            c,
            CallableRef::Method { owner, item }
                if matches!(owner.self_ty, mirui::api::TyRef::Named(p) if p.name == "TextCommitted")
                    && item.name == "text"
        )
    });
    let size_payload_id =
        find_callable(&|c| matches!(c, CallableRef::EventPayload(e) if e.name == "SizeChanged"));
    let size_bind_id =
        find_callable(&|c| matches!(c, CallableRef::EventBind(e) if e.name == "SizeChanged"));

    mod trace_ext {
        use std::cell::RefCell;

        thread_local! {
            pub static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        }

        pub fn clear() {
            LOG.with(|l| l.borrow_mut().clear());
        }

        pub fn push(entry: String) {
            LOG.with(|l| l.borrow_mut().push(entry));
        }

        pub fn take() -> Vec<String> {
            LOG.with(|l| core::mem::take(&mut *l.borrow_mut()))
        }

        #[mirui::native(namespace = "ev_trace", path = "")]
        pub fn note_key(tag: u32, code: u32) {
            push(format!("k:{tag}:{code}"));
        }

        #[mirui::native(namespace = "ev_trace", path = "")]
        pub fn note_text(text: &str) {
            push(format!("t:{text}"));
        }

        #[mirui::native(namespace = "ev_trace", path = "")]
        pub fn note_size(w: mirui::types::Fixed, h: mirui::types::Fixed) {
            push(format!("s:{}x{}", w.to_int(), h.to_int()));
        }

        #[mirui::event]
        pub fn app_key(ev: event!(mirui::input::event::input::Key)) {
            push(format!("app:{}", ev.code));
        }

        mirui::native_manifest! {
            pub EvTrace;
            namespace = "ev_trace";
            version = 1;
            fns: [note_key, note_text, note_size];
        }
    }

    // Native reference app:
    // - `outer` consumes Key(2) (returns true), propagates Key(3) (returns false)
    // - `inner` consumes Key(1) (returns true), propagates Key(2) and Key(3) (returns false)
    // - `inner` records TextCommitted via `ev.text()` and SizeChanged via `ev.new`
    // - App-level `on_event(Key::EVENT, ...)` catches Key(3)
    let run_native = || -> Vec<String> {
        trace_ext::clear();
        let mut app = App::headless(200, 100);
        app.on_event(Key::EVENT, trace_ext::app_key::callback());
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            mirui::ui! {
                Column (id: "outer", width: 200, height: 100) {
                    View (id: "inner", width: 80, height: 40)
                        on Key(|ev| {
                            trace_ext::note_key(1, ev.code);
                            ev.code == 1
                        })
                        on TextCommitted(|ev| {
                            trace_ext::note_text(ev.text());
                        })
                        on SizeChanged(|ev| {
                            trace_ext::note_size(ev.new.width, ev.new.height);
                        })
                } on Key(|ev| {
                    trace_ext::note_key(2, ev.code);
                    ev.code == 2
                })
            };
        });
        app.step();

        let inner = app.world.resource::<IdMap>().unwrap().get("inner").unwrap();
        app.world.insert_resource(FocusState {
            focused: Some(inner),
        });
        let root = app.world.resource::<WidgetRoot>().map(|r| r.0);
        for code in [1u32, 2, 3] {
            dispatch_input(
                &mut app.world,
                root,
                &InputEvent::Key {
                    code,
                    physical: None,
                    pressed: true,
                    modifiers: None,
                    repeat: None,
                },
                code,
                200,
                100,
            );
        }
        dispatch_input(
            &mut app.world,
            root,
            &InputEvent::TextCommitted(TextCommitted::new("abc")),
            4,
            200,
            100,
        );
        app.world.get_mut::<Style>(inner).unwrap().layout.width =
            Dimension::Px(Fixed::from_int(140));
        app.world.insert(inner, mirui::ui::dirty::Dirty);
        app.step();
        trace_ext::take()
    };

    let expected = run_native();
    assert_eq!(
        expected,
        vec![
            "s:80x40", "k:1:1", "k:1:2", "k:2:2", "k:1:3", "k:2:3", "app:3", "t:abc", "s:140x40",
        ]
    );

    // VM module using `EventBind` for Key, TextCommitted, and SizeChanged.
    let key_slots = <Key as ApiType>::SLOTS as u16;
    let size_slots = <SizeChanged as ApiType>::SLOTS as u16;
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let t_desc = trace_ext::EvTrace::description();
    let t_dep = b.add_native_dependency(t_desc.namespace, t_desc.version, t_desc.fingerprint);

    let key_payload_imp = b.add_native_import(m_dep, key_payload_id, 0, key_slots);
    let key_bind_imp = b.add_native_import(m_dep, key_bind_id, 1, 0);
    let tc_payload_imp = b.add_native_import(m_dep, tc_payload_id, 0, 1);
    let tc_bind_imp = b.add_native_import(m_dep, tc_bind_id, 1, 0);
    let tc_text_imp = b.add_native_import(m_dep, tc_text_id, 1, 1);
    let size_payload_imp = b.add_native_import(m_dep, size_payload_id, 0, size_slots);
    let size_bind_imp = b.add_native_import(m_dep, size_bind_id, 1, 0);
    let note_key_imp = b.add_native_import(t_dep, 0, 2, 0);
    let note_text_imp = b.add_native_import(t_dep, 1, 1, 0);
    let note_size_imp = b.add_native_import(t_dep, 2, 2, 0);

    let c1 = b.add_const(Val::u32(1));
    let c2 = b.add_const(Val::u32(2));
    let cmp_eq_u32 = ((CmpOp::Eq as u8) << 4) | (NumKind::U32 as u8);

    // `on_key(tag, consume_code)`: loads `Key`, calls `note_key(tag, key.code)`, returns `key.code == consume_code`.
    let make_key_handler = |b: &mut ModuleBuilder, name: &str, tag_const: u16| {
        b.add_function_slots(
            name,
            FunctionFlags::SCOPED_STRINGS,
            slots(0, 1, key_slots, key_slots + 4),
            vec![
                Inst::new(Op::NativeCall, 0, key_payload_imp),
                Inst::new(Op::StoreSlots, key_slots as u8, 0),
                Inst::new(Op::PushConst, 0, tag_const),
                Inst::new(Op::LoadLocal, 0, 0), // Key.code is slot 0
                Inst::new(Op::NativeCall, 0, note_key_imp),
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::PushConst, 0, tag_const),
                Inst::new(Op::Cmp, cmp_eq_u32, 0),
                Inst::op(Op::Ret),
            ],
        )
    };
    let inner_key_fn = make_key_handler(&mut b, "inner_key", c1);
    let outer_key_fn = make_key_handler(&mut b, "outer_key", c2);

    let on_text_fn = b.add_function_slots(
        "on_text",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 0, 4),
        vec![
            Inst::new(Op::NativeCall, 0, tc_payload_imp),
            Inst::new(Op::NativeCall, 0, tc_text_imp),
            Inst::new(Op::NativeCall, 0, note_text_imp),
            Inst::op(Op::Ret),
        ],
    );

    let on_size_fn = b.add_function_slots(
        "on_size",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, size_slots, size_slots + 4),
        vec![
            Inst::new(Op::NativeCall, 0, size_payload_imp),
            Inst::new(Op::StoreSlots, size_slots as u8, 0),
            Inst::new(Op::LoadLocal, 3, 0), // SizeChanged.new.width
            Inst::new(Op::LoadLocal, 4, 0), // SizeChanged.new.height
            Inst::new(Op::NativeCall, 0, note_size_imp),
            Inst::op(Op::Ret),
        ],
    );

    let spawn_col = mirui_spawn_fn(&mut b, m_dep, "Column");
    let spawn_view = mirui_spawn_fn(&mut b, m_dep, "View");
    let w200 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(200)));
    let w80 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(80)));
    let h100 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(100)));
    let h40 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(40)));
    let root_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w200,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h100,
        },
        BlueprintOp::BindEvent {
            event_id: ModuleEventSchema::NATIVE_BIND_BASE + key_bind_imp,
            fn_idx: outer_key_fn,
            captures: None,
        },
        BlueprintOp::SpawnNative { fn_idx: spawn_view },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w80,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h40,
        },
        BlueprintOp::BindEvent {
            event_id: ModuleEventSchema::NATIVE_BIND_BASE + key_bind_imp,
            fn_idx: inner_key_fn,
            captures: None,
        },
        BlueprintOp::BindEvent {
            event_id: ModuleEventSchema::NATIVE_BIND_BASE + tc_bind_imp,
            fn_idx: on_text_fn,
            captures: None,
        },
        BlueprintOp::BindEvent {
            event_id: ModuleEventSchema::NATIVE_BIND_BASE + size_bind_imp,
            fn_idx: on_size_fn,
            captures: None,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let mount_fn = b.add_function(
        "mount",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, root_bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount", mount_fn, 0);

    trace_ext::clear();
    let mut vm = App::headless(200, 100);
    vm.on_event(Key::EVENT, trace_ext::app_key::callback());
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<trace_ext::EvTrace>()
            .unwrap(),
    );
    let vroot = vm.spawn_root().id();
    let mod_id = VmRuntime::load_mrvm(&mut vm.world, Rc::from(b.encode())).expect("load");
    VmRuntime::mount(&mut vm.world, vroot, mod_id, "mount", &[]).expect("mount");
    let vouter = vm.world.get::<mirui::ui::Children>(vroot).unwrap().0[0];
    let vinner = vm.world.get::<mirui::ui::Children>(vouter).unwrap().0[0];
    register_id(&mut vm.world, "outer", vouter);
    register_id(&mut vm.world, "inner", vinner);
    vm.step();

    let inner = vm.world.resource::<IdMap>().unwrap().get("inner").unwrap();
    vm.world.insert_resource(FocusState {
        focused: Some(inner),
    });
    let root = vm.world.resource::<WidgetRoot>().map(|r| r.0);
    for code in [1u32, 2, 3] {
        dispatch_input(
            &mut vm.world,
            root,
            &InputEvent::Key {
                code,
                physical: None,
                pressed: true,
                modifiers: None,
                repeat: None,
            },
            code,
            200,
            100,
        );
    }
    dispatch_input(
        &mut vm.world,
        root,
        &InputEvent::TextCommitted(TextCommitted::new("abc")),
        4,
        200,
        100,
    );
    vm.world.get_mut::<Style>(inner).unwrap().layout.width = Dimension::Px(Fixed::from_int(140));
    vm.world.insert(inner, mirui::ui::dirty::Dirty);
    vm.step();

    assert_eq!(vm.world.resource::<VmRuntime>().unwrap().last_trap(), None);
    let actual = trace_ext::take();
    assert_eq!(actual, expected);
}

/// `ModuleResourcesPlugin::with_native_api` registers an extension's
/// `NativeApi` before pre-seeded modules link, so a managed module can call
/// described functions and attach described components immediately.
#[test]
fn module_resources_plugin_with_native_api_registers_and_links_extension() {
    use mirui::api::ApiType;
    use mirvm::{Module, ModuleResourcesPlugin};

    mod plugin_ext {
        use mirui::component;

        #[mirui::native(namespace = "plugin_ext", component)]
        #[component]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Badge {
            pub level: u32,
        }

        #[mirui::native(namespace = "plugin_ext", path = "")]
        pub fn boost(x: u32) -> u32 {
            x.saturating_mul(3).saturating_add(1)
        }

        mirui::native_manifest! {
            pub PluginExt;
            namespace = "plugin_ext";
            version = 1;
            types: [Badge];
            fns: [boost];
            components: [Badge];
        }
    }

    let desc = plugin_ext::PluginExt::description();
    let boost_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "boost" => Some(id),
            _ => None,
        })
        .expect("boost callable");
    let badge_attach_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::ComponentAttach(comp) if comp.name == "Badge" => Some(id),
            _ => None,
        })
        .expect("Badge attach callable");

    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    let boost_imp = b.add_native_import(dep, boost_id, 1, 1);
    let attach_imp = b.add_native_import(
        dep,
        badge_attach_id,
        1 + <plugin_ext::Badge as ApiType>::SLOTS as u16,
        0,
    );

    // `apply(entity, x) -> u32`: computes `boost(x)`, attaches `Badge { level }`, returns `level`.
    let apply_fn = b.add_function_slots(
        "apply",
        FunctionFlags::SCOPED_STRINGS,
        slots(2, 1, 3, 6),
        vec![
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, boost_imp),
            Inst::new(Op::StoreLocal, 2, 0),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::NativeCall, 0, attach_imp),
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::op(Op::Ret),
        ],
    );
    let module = Module::from_mrvm(b.encode()).expect("valid mrvm");

    let mut app = App::headless(32, 32);
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_native_api::<plugin_ext::PluginExt>()
            .with_static("ext_mod", module),
    );
    let mod_id = ModuleResourcesPlugin::resolve_module_id(&mut app.world, "ext_mod")
        .expect("pre-seeded module linked against plugin_ext");

    let target = app.world.spawn_empty();
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(apply_fn),
        &[Val::from_entity(target), Val::u32(7)],
        &mut out,
    )
    .expect("call apply");

    assert_eq!(out[0].as_u32(), Ok(22));
    assert_eq!(
        app.world.get::<plugin_ext::Badge>(target),
        Some(&plugin_ext::Badge { level: 22 })
    );
}

#[test]
fn borrowed_resources_font_manager_and_path_store_get_through_vm() {
    use mirui::api::{ApiType, ApiValue, Mirui, TyRef};
    use mirui::render::font::FontToken;
    use mirui::render::path::{Path, PathStore};
    use mirui::types::Rect;

    mod path_ids {
        use mirui::render::path::PathId;

        #[mirui::native(namespace = "path_ids", resource)]
        #[derive(Clone, Copy)]
        pub struct TestPathIds {
            pub valid: PathId,
            pub missing: PathId,
        }

        #[mirui::native(namespace = "path_ids")]
        impl TestPathIds {
            pub fn valid(&self) -> PathId {
                self.valid
            }
            pub fn missing(&self) -> PathId {
                self.missing
            }
        }

        mirui::native_manifest! {
            pub PathIdsApi;
            namespace = "path_ids";
            version = 1;
            types: [TestPathIds];
            impls: [TestPathIds];
            resources: [TestPathIds];
        }
    }

    let desc = Mirui::description();
    let ids_desc = path_ids::PathIdsApi::description();
    let find_res_get = |d: &mirui::api::ApiDescription, name: &str| {
        d.callables()
            .find_map(|(id, c)| match c {
                CallableRef::ResourceGet(r)
                    if matches!(r.ty, TyRef::Named(p) if p.name == name) =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing ResourceGet for {name}"))
    };
    let find_res_try_get = |d: &mirui::api::ApiDescription, name: &str| {
        d.callables()
            .find_map(|(id, c)| match c {
                CallableRef::ResourceTryGet(r)
                    if matches!(r.ty, TyRef::Named(p) if p.name == name) =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing ResourceTryGet for {name}"))
    };
    let find_method = |d: &mirui::api::ApiDescription, ty_name: &str, method: &str| {
        d.callables()
            .find_map(|(id, c)| match c {
                CallableRef::Method { owner, item, .. }
                    if matches!(owner.self_ty, TyRef::Named(p) if p.name == ty_name)
                        && item.name == method =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing method {ty_name}::{method}"))
    };

    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::ALL);
    let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    let ids_dep =
        b.add_native_dependency(ids_desc.namespace, ids_desc.version, ids_desc.fingerprint);

    let fm_get = b.add_native_import(dep, find_res_get(desc, "FontManager"), 0, 1);
    let fm_resolve = b.add_native_import(dep, find_method(desc, "FontManager", "resolve"), 2, 1);
    let handle_as_ref = b.add_native_import(dep, find_method(desc, "Handle", "as_ref"), 1, 1);
    let font_size = b.add_native_import(dep, find_method(desc, "Font", "size"), 1, 1);

    let ps_try_get = b.add_native_import(dep, find_res_try_get(desc, "PathStore"), 0, 2);
    let ps_cap = b.add_native_import(dep, find_method(desc, "PathStore", "capacity"), 1, 1);
    let ps_len = b.add_native_import(dep, find_method(desc, "PathStore", "len"), 1, 1);
    let ps_get = b.add_native_import(dep, find_method(desc, "PathStore", "get"), 2, 3);
    let ps_remove = b.add_native_import(dep, find_method(desc, "PathStore", "remove"), 2, 4);
    let path_bbox = b.add_native_import(
        dep,
        find_method(desc, "Path", "bbox"),
        1,
        1 + <Rect as ApiType>::SLOTS as u16,
    );

    let ids_res = b.add_native_import(ids_dep, find_res_get(ids_desc, "TestPathIds"), 0, 2);
    let ids_valid =
        b.add_native_import(ids_dep, find_method(ids_desc, "TestPathIds", "valid"), 2, 1);
    let ids_missing = b.add_native_import(
        ids_dep,
        find_method(ids_desc, "TestPathIds", "missing"),
        2,
        1,
    );

    let default_key = b.add_str(FontToken::Default.cache_key());
    let default_key_c = b.add_const(Val::const_str(default_key));

    // fn font_default_size() -> u32
    let font_size_fn = b.add_function_slots(
        "font_default_size",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 4),
        vec![
            Inst::new(Op::NativeCall, 0, fm_get),
            Inst::new(Op::PushConst, 0, default_key_c),
            Inst::new(Op::NativeCall, 0, fm_resolve),
            Inst::new(Op::NativeCall, 0, handle_as_ref),
            Inst::new(Op::NativeCall, 0, font_size),
            Inst::op(Op::Ret),
        ],
    );

    // fn helper_get_path(id: PathId) -> Result<&Path, PathStoreError> (3 slots)
    // Tests returning a `&Path` from a scoped helper across a frame boundary.
    let helper_get_fn = b.add_function_slots(
        "helper_get_path",
        FunctionFlags::SCOPED_STRINGS,
        slots(1, 3, 3, 6),
        vec![
            Inst::new(Op::NativeCall, 0, ps_try_get), // [tag, ps_handle]
            Inst::new(Op::StoreLocal, 2, 0),          // local 2 = ps_handle
            Inst::new(Op::StoreLocal, 1, 0),          // local 1 = tag
            Inst::new(Op::LoadLocal, 2, 0),           // ps_handle
            Inst::new(Op::LoadLocal, 0, 0),           // id
            Inst::new(Op::NativeCall, 0, ps_get),     // [tag, ref_or_err0, err1]
            Inst::op(Op::Ret),
        ],
    );

    // fn path_stats_and_bbox() -> (u32 cap, u32 len, u32 res_tag, u32 opt_tag, Rect(4))
    let path_bbox_fn = b.add_function_slots(
        "path_stats_and_bbox",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 8, 8, 12),
        vec![
            Inst::new(Op::NativeCall, 0, ps_try_get),
            Inst::new(Op::StoreLocal, 2, 0), // local 2 = ps_handle
            Inst::op(Op::Pop),               // drop Some tag
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::NativeCall, 0, ps_cap),
            Inst::new(Op::StoreLocal, 3, 0), // local 3 = cap
            Inst::new(Op::LoadLocal, 2, 0),
            Inst::new(Op::NativeCall, 0, ps_len),
            Inst::new(Op::StoreLocal, 4, 0), // local 4 = len
            // Fetch valid PathId from TestPathIds resource, call scoped helper
            Inst::new(Op::NativeCall, 0, ids_res),
            Inst::new(Op::NativeCall, 0, ids_valid),
            Inst::new(Op::CallN, 0, helper_get_fn),
            Inst::new(Op::StoreLocal, 7, 0), // err1 / pad
            Inst::new(Op::StoreLocal, 6, 0), // &Path Ref(Heap)
            Inst::new(Op::StoreLocal, 5, 0), // res_tag (0 = Ok, 1 = Err)
            // Push cap, len, res_tag
            Inst::new(Op::LoadLocal, 3, 0),
            Inst::new(Op::LoadLocal, 4, 0),
            Inst::new(Op::LoadLocal, 5, 0),
            // Deref &Path via RefLoad(1, 0) and call Path::bbox
            Inst::new(Op::LoadLocal, 6, 0),
            Inst::new(Op::RefLoad, 1, 0),
            Inst::new(Op::NativeCall, 0, path_bbox), // pushes [opt_tag, x, y, w, h]
            Inst::op(Op::Ret),
        ],
    );

    // fn path_get_missing_tag() -> u32 (returns Result tag: 1 = Err)
    let path_get_missing_fn = b.add_function_slots(
        "path_get_missing_tag",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 1, 0, 6),
        vec![
            Inst::new(Op::NativeCall, 0, ids_res),
            Inst::new(Op::NativeCall, 0, ids_missing),
            Inst::new(Op::CallN, 0, helper_get_fn), // [tag, s1, s2]
            Inst::op(Op::Pop),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // fn try_remove_borrowed() -> () (must trap InvalidHandle)
    let remove_borrowed_fn = b.add_function_slots(
        "try_remove_borrowed",
        FunctionFlags::SCOPED_STRINGS,
        slots(0, 0, 2, 6),
        vec![
            Inst::new(Op::NativeCall, 0, ps_try_get),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::op(Op::Pop),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::NativeCall, 0, ids_res),
            Inst::new(Op::NativeCall, 0, ids_valid),
            Inst::new(Op::NativeCall, 0, ps_remove),
            Inst::new(Op::PopSlots, 4, 0),
            Inst::op(Op::Ret),
        ],
    );

    let mut app = App::headless(32, 32);
    let rt = VmRuntime::new()
        .with_native_api::<path_ids::PathIdsApi>()
        .expect("register PathIdsApi");
    app.world.insert_resource(rt);

    let mut store = PathStore::new(8).expect("path store");
    let expected_path = Path::rect(
        Fixed::from_int(2),
        Fixed::from_int(3),
        Fixed::from_int(14),
        Fixed::from_int(9),
    );
    let expected_bbox = expected_path.bbox().expect("expected bbox");
    let valid_id = store.insert(expected_path).expect("insert path");
    let removed_id = store
        .insert(Path::rect(Fixed::ZERO, Fixed::ZERO, Fixed::ONE, Fixed::ONE))
        .expect("insert temp path");
    store.remove(removed_id).expect("remove temp path");
    app.world.insert_resource(store);
    app.world.insert_resource(path_ids::TestPathIds {
        valid: valid_id,
        missing: removed_id,
    });

    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load module");

    // 1. FontManager borrowed resource + Handle<Font>::as_ref + Font::size
    let mut size_out = [Val::UNIT];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(font_size_fn),
        &[],
        &mut size_out,
    )
    .expect("font_default_size");
    assert_eq!(size_out[0].as_u32(), Ok(8));

    // 2. PathStore borrowed resource + PathStore::get -> Result<&Path, _> + Path::bbox
    let mut stats_out = [Val::UNIT; 8];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(path_bbox_fn),
        &[],
        &mut stats_out,
    )
    .expect("path_stats_and_bbox");
    assert_eq!(stats_out[0].as_u32(), Ok(8), "capacity");
    assert_eq!(stats_out[1].as_u32(), Ok(1), "len");
    assert_eq!(stats_out[2].as_u32(), Ok(0), "Result::Ok");
    assert_eq!(stats_out[3].as_u32(), Ok(1), "Option::Some");
    let mut pure_cx = NativeCx::pure();
    let got_bbox =
        <Rect as ApiValue>::read::<VmAbi>(&mut pure_cx, &stats_out[4..8], 0).expect("decode Rect");
    assert_eq!(got_bbox, expected_bbox);

    // 3. Removed PathId returns Result::Err without trapping.
    let mut missing_out = [Val::UNIT];
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(path_get_missing_fn),
        &[],
        &mut missing_out,
    )
    .expect("path_get_missing_tag");
    assert_eq!(missing_out[0].as_u32(), Ok(1), "Result::Err");

    // 4. Scoped execution released all temporary Path handles and reuses put_ref heap buffers.
    let heap_after_first = {
        let rt = app.world.resource::<VmRuntime>().expect("runtime");
        assert_eq!(
            rt.native_handle_counts().0,
            0,
            "scoped calls release all temporary opaque handles"
        );
        rt.heap_bytes_used(mod_id)
    };
    VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(path_bbox_fn),
        &[],
        &mut stats_out,
    )
    .expect("second path_stats_and_bbox");
    {
        let rt = app.world.resource::<VmRuntime>().expect("runtime");
        assert_eq!(rt.native_handle_counts().0, 0);
        assert_eq!(
            rt.heap_bytes_used(mod_id),
            heap_after_first,
            "repeated scoped put_ref calls reuse freed heap slots without leaking"
        );
    }

    // 5. Mutating the borrowed World PathStore traps InvalidHandle.
    let err = VmRuntime::call_slots(
        &mut app.world,
        mod_id,
        FnId(remove_borrowed_fn),
        &[],
        &mut [],
    )
    .expect_err("mutating borrowed PathStore must trap");
    assert!(
        matches!(&err, VmError::Trap(info) if info.code == TrapCode::Native(Trap::InvalidHandle)),
        "expected InvalidHandle trap, got {err:?}"
    );
}
