#![cfg(feature = "std")]
//! Native calls inside VM callbacks: callback-scoped command staging (D6),
//! the dispatched event, opaque handle lifetimes, heap reclaim on reload and
//! an ESP-sized limits preset.

use std::rc::Rc;

use mirui::api::{CallableRef, NativeApi};
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::IdMap;
use mirui_schema::event::EventId;
use mirui_schema::widget::WidgetId;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, FunctionSlots, Inst, ModelFieldSchema,
    ModuleBuilder, Op,
};
use mirvm::native::{NativeCx, NativeThunk, Trap, VmAbi};
use mirvm::runtime::{FnId, ModuleId, VmLimits, VmRuntime};
use mirvm::val::{Val, ValTag};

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

    /// Placeholder; tests replace its thunk with one that reads the event.
    #[native]
    pub fn tap_x() -> i32 {
        0
    }

    mirui::native_manifest! {
        pub VmRt;
        namespace = "vmrt";
        version = 1;
        types: [Token];
        impls: [Token];
        fns: [tap_x];
        commands: [LogCommands_for_DeferredCommands];
    }
}

use ext::{Log, LogCommands, VmRt};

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

fn runtime(limits: VmLimits) -> VmRuntime {
    let mut rt = VmRuntime::new().with_vm_limits(limits);
    let mut thunks: Vec<NativeThunk> = VmRt::thunks::<VmAbi>();
    thunks[usize::from(local_id("tap_x"))] = read_tap_x;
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
    let button_id = b.add_str("probe_button");
    let doomed_id = b.add_str("doomed_button");
    let blueprint = b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Button as u16,
        },
        BlueprintOp::SetNamedId { str_idx: button_id },
        BlueprintOp::BindEvent {
            event_id: EventId::Tap as u16,
            captures: None,
            fn_idx: on_tap,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Button as u16,
        },
        BlueprintOp::SetNamedId { str_idx: doomed_id },
        BlueprintOp::BindEvent {
            event_id: EventId::Tap as u16,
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
fn esp32_limits_preset_runs_a_representative_callback() {
    let limits = VmLimits::ESP32;
    // Value stack, one module's strings and heap fit in 24 KiB of SRAM.
    assert!(limits.ram_bytes() <= 24 * 1024, "{}", limits.ram_bytes());
    assert!(limits.max_call_depth >= 8);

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
