#![cfg(feature = "std")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

use mirui::api::{ApiType, CallableRef, NativeApi, PropMode};
use mirui::app::App;
use mirui::core::i18n::{I18n, Locale};
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::Entity;
use mirui::types::{Dimension, Fixed};
use mirui::ui::widgets::Text;
use mirui::ui::{Children, ComputedRect, IdMap, Style};
use mirui_schema::prop::{PropId, PropertyEffectRole};
use mirvm::error::{VerifyError, VmError};
use mirvm::format::{
    BlueprintOp, BundleAssetKind, CapabilityMask, ExportKind, FunctionFlags, FunctionSlots, Inst,
    ModelFieldSchema, ModuleBuilder, ModuleEventSchema, Op, VerifyLimits, verify_module,
};
use mirvm::num::{ArithOp, NumKind};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::{ScratchBuf, TempArena, Val};

struct CountingAlloc;

thread_local! {
    static TRACK_ALLOCS: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

fn record_alloc() {
    let _ = TRACK_ALLOCS.try_with(|tracking| {
        if tracking.get() {
            let _ = ALLOC_COUNT.try_with(|count| count.set(count.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_alloc();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL_ALLOC: CountingAlloc = CountingAlloc;

fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOC_COUNT.with(|c| c.set(0));
    TRACK_ALLOCS.with(|t| t.set(true));
    let result = f();
    TRACK_ALLOCS.with(|t| t.set(false));
    (result, ALLOC_COUNT.with(Cell::get))
}

fn text_of(world: &mirui::ecs::World, entity: Entity) -> Option<String> {
    world
        .get::<Text>(entity)
        .map(|t| t.resolve(None).into_owned())
}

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

fn mirui_fn_id(name: &str) -> u16 {
    mirui::api::Mirui::description()
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing mirui fn {name}"))
}

fn counter_label(world: &mirui::ecs::World, root: Entity) -> Entity {
    let col = world.get::<Children>(root).unwrap().0[0];
    world.get::<Children>(col).unwrap().0[0]
}

fn build_counter_mirx(prefix: &str, extra_step_field: bool) -> Rc<[u8]> {
    let mut b = ModuleBuilder::new().with_capabilities(
        CapabilityMask::UI_TREE
            .union(CapabilityMask::MODELS)
            .union(CapabilityMask::HOST_WRITE),
    );
    let mut fields = vec![("count", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0))];
    if extra_step_field {
        fields.push(("step", ModelFieldSchema::FLAG_OBSERVED, Val::i32(5)));
    }
    b.add_model("Counter", false, &fields);

    let mirui_desc = mirui::api::Mirui::description();
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let lang_dep = b.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
    let fmt_i32 = b.add_native_import(
        lang_dep,
        mirvm::lang::intrinsic_id("fmt::i32").unwrap(),
        6,
        0,
    );
    let apply_text = b.add_native_import(m_dep, mirui_fn_id("apply_text_str"), 2, 1);

    let prefix_str = b.add_str(prefix);
    let c_prefix = b.add_const(Val::const_str(prefix_str));
    let btn_text_str = b.add_str("+1");
    let c_btn_text = b.add_const(Val::const_str(btn_text_str));
    let c_fill = b.add_const(Val::u32(' ' as u32));
    let c_zero_pad = b.add_const(Val::u32(1 << 4));
    let c_width4 = b.add_const(Val::u32(4));
    let c_no_prec = b.add_const(Val::u32(u32::MAX));

    // fn 0: render_label(entity, mode) -> () formatting "{prefix}{count:04}"
    let render_fn = b.add_function_slots(
        "render_label",
        FunctionFlags(FunctionFlags::EFFECT.0 | FunctionFlags::SCOPED_STRINGS.0),
        FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 2,
            max_stack: 10,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_prefix),
            Inst::op(Op::StrNew),
            Inst::op(Op::Dup),
            Inst::new(Op::ModelLoadField, 0xff, 0),
            Inst::new(Op::PushConst, 0, c_fill),
            Inst::new(Op::PushConst, 0, c_zero_pad),
            Inst::new(Op::PushConst, 0, c_width4),
            Inst::new(Op::PushConst, 0, c_no_prec),
            Inst::new(Op::NativeCall, 0, fmt_i32),
            Inst::new(Op::NativeCall, 0, apply_text),
            Inst::op(Op::Pop),
            Inst::op(Op::Ret),
        ],
    );

    // fn 1: on_tap() -> () (count += 1; commit)
    let tap_fn = b.add_function(
        "on_tap",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::ModelLoadFieldUntracked, 0xff, 0),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::Arith, (ArithOp::Add as u8) << 4 | NumKind::I32 as u8, 0),
            Inst::new(Op::ModelStoreField, 0xff, 0),
            Inst::new(Op::ModelCommit, 0xff, 0),
            Inst::op(Op::Return),
        ],
    );

    let spawn_col = mirui_spawn_fn(&mut b, m_dep, "Column");
    let spawn_text = mirui_spawn_fn(&mut b, m_dep, "Text");
    let spawn_button = mirui_spawn_fn(&mut b, m_dep, "Button");
    let tap_bind_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::EventBind(e) if e.name == "Tap" => Some(id),
            _ => None,
        })
        .expect("missing EventBind for Tap");
    let tap_bind_imp = b.add_native_import(m_dep, tap_bind_id, 1, 0);

    let bp_idx = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SpawnNative { fn_idx: spawn_text },
        BlueprintOp::BindNativeProp {
            fn_idx: render_fn,
            role: PropertyEffectRole::Display,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnNative {
            fn_idx: spawn_button,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::TextContent as u16,
            const_idx: c_btn_text,
        },
        BlueprintOp::BindEvent {
            event_id: ModuleEventSchema::NATIVE_BIND_BASE + tap_bind_imp,
            captures: None,
            fn_idx: tap_fn,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    // mount_counter(parent: Entity) -> Entity
    let compose_fn = b.add_function(
        "mount_counter",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp_idx),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount_counter", compose_fn, 0);

    Rc::from(b.encode_mirx().expect("encode counter mirx"))
}

#[test]
fn verifier_rejects_malformed_and_disallowed_modules() {
    // 1. Bad magic
    let mut bad_magic = ModuleBuilder::new().encode();
    bad_magic[0] = b'X';
    assert_eq!(
        verify_module(&bad_magic, &VerifyLimits::default()).unwrap_err(),
        VerifyError::BadMagic
    );

    // 2. Schema ABI fingerprint mismatch
    let mut bad_abi = ModuleBuilder::new().encode();
    bad_abi[8] ^= 0xff;
    assert!(matches!(
        verify_module(&bad_abi, &VerifyLimits::default()).unwrap_err(),
        VerifyError::AbiFingerprintMismatch { .. }
    ));

    // 3. Disallowed capability
    let cap_mod = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::MODELS))
        .encode();
    let strict_limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::UI_TREE,
        ..VerifyLimits::default()
    };
    assert!(matches!(
        verify_module(&cap_mod, &strict_limits).unwrap_err(),
        VerifyError::CapabilityDenied { .. }
    ));

    // 4. Out-of-bounds jump
    let mut bad_jmp = ModuleBuilder::new();
    bad_jmp.add_function(
        "bad",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::new(Op::Jump, 0, 99), Inst::op(Op::Return)],
    );
    assert!(matches!(
        verify_module(&bad_jmp.encode(), &VerifyLimits::default()).unwrap_err(),
        VerifyError::JumpOutOfBounds { .. }
    ));

    // 5. Out-of-bounds local
    let mut bad_local = ModuleBuilder::new();
    bad_local.add_function(
        "bad",
        FunctionFlags::NONE,
        0,
        1,
        2,
        vec![Inst::new(Op::LoadLocal, 4, 0), Inst::op(Op::ReturnVal)],
    );
    assert!(matches!(
        verify_module(&bad_local.encode(), &VerifyLimits::default()).unwrap_err(),
        VerifyError::LocalOutOfBounds { .. }
    ));

    // 6. Stack overflow (> 64)
    let mut bad_stack = ModuleBuilder::new();
    bad_stack.add_function(
        "bad",
        FunctionFlags::NONE,
        0,
        0,
        80,
        vec![Inst::op(Op::Return)],
    );
    assert!(matches!(
        verify_module(&bad_stack.encode(), &VerifyLimits::default()).unwrap_err(),
        VerifyError::StackOverflow { .. }
    ));
}

#[test]
fn val_layout_temp_arena_and_scratch_formatting() {
    assert_eq!(core::mem::size_of::<Val>(), 8);

    let mut arena = TempArena::new();
    let h = arena
        .alloc_transform(mirui::types::Transform::translate(
            Fixed::from_int(12),
            Fixed::from_int(-4),
        ))
        .expect("alloc transform");
    let tr = arena.get_transform(h).expect("get transform");
    assert_eq!(
        tr,
        mirui::types::Transform::translate(Fixed::from_int(12), Fixed::from_int(-4))
    );

    let mut scratch = ScratchBuf::with_capacity(64);
    let (_, allocs) = count_allocs(|| {
        scratch.clear();
        scratch.push_str_bounded("v=").unwrap();
        scratch.write_i32_padded(42, 4).unwrap();
        assert_eq!(scratch.slice(0, scratch.len() as u16), Some("v=0042"));

        scratch.clear();
        // precision = 2 (encoded as 2 + 1 = 3 in bits 0..3), sign_plus (bit 4)
        scratch
            .write_fixed_formatted(Fixed::from_f32(1.5), 0, 3 | (1 << 4))
            .unwrap();
        scratch.push_str_bounded(" ").unwrap();
        // zero_pad (bit 3) | upper_hex kind = 2 (bits 5..7)
        scratch
            .write_u32_formatted(0x2a, 4, (1 << 3) | (2 << 5))
            .unwrap();
        assert_eq!(scratch.slice(0, scratch.len() as u16), Some("+1.50 002A"));
    });
    assert_eq!(allocs, 0, "scratch formatting must not heap-allocate");
}

#[test]
fn fuel_exhaustion_halts_infinite_loop() {
    let mut b = ModuleBuilder::new();
    let f = b.add_function(
        "spin",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::new(Op::Jump, 0, 0)],
    );
    let bytes: Rc<[u8]> = Rc::from(b.encode());
    let mut app = App::headless(120, 80);
    let module_id = VmRuntime::load_mrvm(&mut app.world, bytes).expect("load");
    app.world.resource_mut::<VmRuntime>().unwrap().fuel_budget = 64;
    let err = VmRuntime::call(&mut app.world, module_id, FnId(f), &[]).unwrap_err();
    assert_eq!(err, VmError::OutOfFuel);
}

#[test]
fn remote_native_checks_distinguish_empty_dense_sparse_and_mismatched_dependencies() {
    use mirvm::Module;
    use mirvm::native::{
        NativeCalls, NativeDependency, NativeIssue, NativeMismatch, NativeSupport,
    };

    let required = NativeDependency {
        namespace: "ext",
        version: 2,
        fingerprint: 0xefff_ffff_ffff_ffff,
    };
    let mut builder = ModuleBuilder::new();
    let ext =
        builder.add_native_dependency(required.namespace, required.version, required.fingerprint);
    let empty = Module::from_mrvm(builder.encode()).unwrap();
    let support = |dependency, calls| NativeSupport::new(dependency, calls, &[]).unwrap();
    let dense = support(required, NativeCalls::Dense(0));
    assert!(empty.native_issues(&[dense]).unwrap().is_empty());
    assert_eq!(
        empty.native_issues(&[]).unwrap(),
        [NativeIssue {
            required,
            reason: NativeMismatch::MissingNamespace
        }]
    );
    for id in [0, 1, 5, u16::MAX] {
        builder.add_native_import(ext, id, 0, 0);
    }
    let module = Module::from_mrvm(builder.encode()).unwrap();
    for (actual, reason) in [
        (
            NativeDependency {
                version: 7,
                ..required
            },
            NativeMismatch::Version { available: 7 },
        ),
        (
            NativeDependency {
                fingerprint: 1,
                ..required
            },
            NativeMismatch::Fingerprint { available: 1 },
        ),
    ] {
        assert_eq!(
            module
                .native_issues(&[support(actual, NativeCalls::Dense(2))])
                .unwrap(),
            [NativeIssue { required, reason }]
        );
    }
    assert_eq!(module.native_issues(&[dense]).unwrap().len(), 4);
    let sparse = support(required, NativeCalls::Selected(&[1, 5]));
    assert_eq!(
        module.native_issues(&[sparse]).unwrap(),
        [
            NativeIssue {
                required,
                reason: NativeMismatch::MissingCall {
                    import: 0,
                    local_id: 0
                }
            },
            NativeIssue {
                required,
                reason: NativeMismatch::MissingCall {
                    import: 3,
                    local_id: u16::MAX
                }
            },
        ]
    );
    assert!(
        module
            .native_issues(&[support(required, NativeCalls::Dense(65536))])
            .unwrap()
            .is_empty()
    );
    for calls in [
        NativeCalls::Dense(65537),
        NativeCalls::Selected(&[4, 2]),
        NativeCalls::Selected(&[1, 1]),
    ] {
        assert!(NativeSupport::new(required, calls, &[]).is_none());
    }
    for components in [&[1, 1], &[2, 1], &[1, 3]] {
        assert!(NativeSupport::new(required, NativeCalls::Dense(3), components).is_none());
    }
    assert_eq!(
        Module::empty().native_issues(&[]),
        Err(VmError::MissingModuleChunk)
    );
}

#[test]
fn native_import_checks_match_loading_and_allocate_nothing() {
    use mirvm::Module;
    let mut app = App::headless(32, 32);
    VmRuntime::ensure_installed(&mut app.world);
    let check = |app: &mut App<_>, module: Module, expected: Result<(), VmError>| {
        let runtime = app.world.resource::<VmRuntime>().unwrap();
        let (checked, calls) = count_allocs(|| runtime.check_native_imports(&module));
        assert_eq!(checked, expected);
        assert_eq!(calls, 0);
        assert_eq!(
            VmRuntime::instantiate_module(&mut app.world, &module).map(|_| ()),
            expected
        );
    };
    check(&mut app, Module::empty(), Err(VmError::MissingModuleChunk));
    check(
        &mut app,
        load_mirx_mod(build_counter_mirx("ok", false)),
        Ok(()),
    );
    let desc = mirui::api::Mirui::description();
    for (namespace, version, fingerprint) in [
        ("unavailable", 1, 0),
        (
            desc.namespace,
            desc.version.wrapping_add(1),
            desc.fingerprint,
        ),
        (desc.namespace, desc.version, desc.fingerprint ^ 1),
    ] {
        let mut builder = ModuleBuilder::new();
        builder.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
        builder.add_native_dependency(namespace, version, fingerprint);
        check(
            &mut app,
            Module::from_mrvm(builder.encode()).unwrap(),
            Err(VmError::NativeDependencyMismatch { index: 1 }),
        );
    }
    let mut builder = ModuleBuilder::new();
    let lang = builder.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
    let ui = builder.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    builder.add_native_import(lang, mirvm::lang::intrinsic_id("fmt::i32").unwrap(), 6, 0);
    builder.add_native_import(ui, 0, 0, 0);
    builder.add_native_import(lang, u16::MAX, 0, 0);
    check(
        &mut app,
        Module::from_mrvm(builder.encode()).unwrap(),
        Err(VmError::ImportNotLinked { index: 2 }),
    );
}

#[test]
fn selected_calls_check_load_and_reload_against_the_same_sparse_table() {
    use mirui::api::Mirui;
    use mirvm::{Module, ModuleResourcesPlugin};

    const PROFILE: mirvm::NativeProfile = mirvm::native_profile! {
        Mirui => ("mirui", 1, Mirui::BINDING.description.fingerprint, [2, 5]),
    };
    fn importing(id: u16) -> Module {
        let desc = Mirui::description();
        let mut builder = ModuleBuilder::new();
        let ui = builder.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
        let lang = builder.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
        builder.add_native_import(ui, 2, 0, 0);
        builder.add_native_import(lang, mirvm::lang::intrinsic_id("fmt::i32").unwrap(), 6, 0);
        builder.add_native_import(ui, id, 0, 0);
        Module::from_mrvm(builder.encode()).unwrap()
    }
    let allowed = importing(5);
    let denied = importing(1);
    let error = VmError::ImportNotLinked { index: 2 };
    let mut app = App::headless(32, 32);
    app.add_plugin(
        ModuleResourcesPlugin::from_profile(PROFILE).with_static("subset", allowed.clone()),
    );
    let mid = ModuleResourcesPlugin::resolve_module_id(&mut app.world, "subset").unwrap();
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert!(rt.registry.natives().dependency("mirx").is_none());
    assert!(rt.registry.natives().thunk(2).is_none());
    use mirvm::native::{NativeMismatch, NativeSupport};
    let apis = rt
        .registry
        .natives()
        .installed()
        .map(|api| NativeSupport::new(api.dependency(), api.calls(), &[]).unwrap())
        .collect::<Vec<_>>();
    assert!(allowed.native_issues(&apis).unwrap().is_empty());
    let issues = denied.native_issues(&apis).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].reason,
        NativeMismatch::MissingCall {
            import: 2,
            local_id: 1
        }
    );
    let (result, allocs) = count_allocs(|| rt.check_native_imports(&allowed));
    assert_eq!((result, allocs), (Ok(()), 0));
    let (result, allocs) = count_allocs(|| rt.check_native_imports(&denied));
    assert_eq!((result, allocs), (Err(error.clone()), 0));
    assert_eq!(
        VmRuntime::instantiate_module(&mut app.world, &denied),
        Err(error.clone())
    );
    assert_eq!(
        VmRuntime::reload_module(&mut app.world, mid, &denied),
        Err(error)
    );
    assert_eq!(
        VmRuntime::reload_module(&mut app.world, mid, &allowed),
        Ok(())
    );
    let still_selected = app.world.resource::<VmRuntime>().unwrap();
    assert!(still_selected.registry.natives().thunk(2).is_none());
}

#[test]
#[should_panic(expected = "native profile requires an uninitialized VM")]
fn a_profile_cannot_silently_replace_or_widen_an_installed_vm() {
    let mut app = App::headless(32, 32);
    VmRuntime::ensure_installed(&mut app.world);
    app.add_plugin(mirvm::ModuleResourcesPlugin::from_profile(
        mirvm::native_profile! {},
    ));
}

#[test]
fn default_module_plugin_preserves_a_preinstalled_compact_runtime() {
    let mut app = App::headless(32, 32);
    app.add_resource(VmRuntime::from_profile(mirvm::native_profile! {}));
    app.add_plugin(mirvm::ModuleResourcesPlugin::new());
    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert!(rt.registry.natives().dependency("mirui").is_none());
}

#[test]
fn end_to_end_counter_mirx_reactive_and_zero_hot_alloc() {
    counter_mirx_hot_path(u32::MAX);
    counter_mirx_hot_path(0);
}

fn counter_mirx_hot_path(predecode_instructions: u32) {
    let mirx_bytes = build_counter_mirx("Count: ", false);
    let mut app = App::headless(240, 120);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(mirvm::VmLimits {
            predecode_instructions,
            ..Default::default()
        }));
    let root = app.spawn_root().id();

    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(mirx_bytes))
        .expect("load mirx");
    VmRuntime::mount(&mut app.world, root, module_id, "mount_counter", &[]).expect("mount");
    app.step();

    let label = counter_label(&app.world, root);
    assert_eq!(text_of(&app.world, label).as_deref(), Some("Count: 0000"));

    // Warm up one tap cycle so reactive queues have pre-reserved buffers.
    VmRuntime::call(&mut app.world, module_id, FnId(1), &[]).expect("tap 1");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, label).as_deref(), Some("Count: 0001"));

    // Steady-state hot path: VM tap handler + ModelCommit + flush_signal_dirty +
    // reactive Effect re-eval + {:04} formatting + bounded Text write MUST be 0 allocs!
    let (_, allocs_call) = count_allocs(|| {
        VmRuntime::call(&mut app.world, module_id, FnId(1), &[]).expect("tap 2");
    });
    let (_, allocs_flush) = count_allocs(|| {
        flush_signal_dirty(&mut app.world);
    });
    assert_eq!(text_of(&app.world, label).as_deref(), Some("Count: 0002"));
    assert_eq!(
        (allocs_call, allocs_flush),
        (0, 0),
        "steady-state VM tap -> ModelCommit -> reactive Text update must do 0 heap allocations"
    );
}

#[test]
fn responsive_layout_binding_updates_from_mirvm() {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
    let mirui_desc = mirui::api::Mirui::description();
    let m_dep = b.add_native_dependency(
        mirui_desc.namespace,
        mirui_desc.version,
        mirui_desc.fingerprint,
    );
    let dim_slots = <Dimension as ApiType>::SLOTS as u16;
    let dim_px_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Method { owner, item }
                if owner.self_ty == <Dimension as ApiType>::TY && item.name == "px" =>
            {
                Some(id)
            }
            _ => None,
        })
        .expect("Dimension::px");
    let width_apply_id = mirui_desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::CommonPropApply(p) if p.name == "width" => Some(id),
            _ => None,
        })
        .expect("width common prop");
    let dim_px = b.add_native_import(m_dep, dim_px_id, 1, dim_slots);
    let width_apply = b.add_native_import(m_dep, width_apply_id, 2 + dim_slots, 0);
    let spawn_col = mirui_spawn_fn(&mut b, m_dep, "Column");

    let panel_name = b.add_str("panel");
    let w200 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(200)));
    let h100 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(100)));
    let h20 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(20)));
    let half = b.add_const(Val::fixed(Fixed::from_int(2)));
    let mode_update = b.add_const(Val::u32(PropMode::BindUpdate as u32));

    // half_width(entity) -> bool (sets width = Dimension::px((panel.width / 2) as i32))
    let calc_fn = b.add_function_slots(
        "half_width",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 1,
            ret_slots: 1,
            local_slots: 1,
            max_stack: 6,
        },
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLayoutValue, 0, 0),
            Inst::new(Op::PushConst, 0, half),
            Inst::new(
                Op::Arith,
                (ArithOp::Div as u8) << 4 | NumKind::Fixed as u8,
                0,
            ),
            Inst::new(
                Op::Cast,
                (NumKind::Fixed as u8) << 4 | NumKind::I32 as u8,
                0,
            ),
            Inst::new(Op::NativeCall, 0, dim_px),
            Inst::new(Op::PushConst, 0, mode_update),
            Inst::new(Op::NativeCall, 0, width_apply),
            Inst::op(Op::PushTrue),
            Inst::op(Op::Ret),
        ],
    );

    let bp = b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w200,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h100,
        },
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h20,
        },
        BlueprintOp::BindNativeLayoutProp {
            fn_idx: calc_fn,
            dep_count: 1,
            dep_axes: [0, 0, 0, 0],
            dep_named_strs: [panel_name, u16::MAX, u16::MAX, u16::MAX],
        },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    let compose_fn = b.add_function(
        "mount_responsive",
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
    b.add_export(ExportKind::Compose, "mount_responsive", compose_fn, 0);

    let mirx_bytes: Rc<[u8]> = Rc::from(b.encode_mirx().expect("encode"));
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();
    let module_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(mirx_bytes)).expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "mount_responsive", &[]).expect("mount");
    let panel = app.world.get::<Children>(root).unwrap().0[0];
    let bar = app.world.get::<Children>(panel).unwrap().0[0];
    if app.world.resource::<IdMap>().is_none() {
        app.world.insert_resource(IdMap::new());
    }
    app.world
        .resource_mut::<IdMap>()
        .unwrap()
        .insert(std::borrow::Cow::Borrowed("panel"), panel);
    app.step();
    app.step();

    let width = app.world.get::<Style>(bar).map(|s| s.layout.width);
    assert_eq!(width, Some(Dimension::px(100)));
    let computed_w = app.world.get::<ComputedRect>(bar).map(|r| r.0.w);
    assert_eq!(computed_w, Some(Fixed::from_int(100)));
}

#[test]
fn atomic_hot_reload_preserves_state_and_rolls_back_on_error() {
    let v1 = build_counter_mirx("Count: ", false);
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();

    let module_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(v1)).expect("load v1");
    VmRuntime::mount(&mut app.world, root, module_id, "mount_counter", &[]).expect("mount v1");
    app.step();

    // Advance counter to 42.
    for _ in 0..42 {
        VmRuntime::call(&mut app.world, module_id, FnId(1), &[]).expect("inc");
    }
    flush_signal_dirty(&mut app.world);

    let slot_id_before = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(module_id)
        .unwrap()[0];

    let label_v1 = counter_label(&app.world, root);
    assert_eq!(
        text_of(&app.world, label_v1).as_deref(),
        Some("Count: 0042")
    );

    // 1. Corrupted reload MUST fail atomically without touching UI or state.
    let bad_bytes: Rc<[u8]> = Rc::from(b"NOT_A_MIRX_FILE".as_slice());
    assert!(
        mirvm::Module::from_mirx(bad_bytes)
            .and_then(|m| VmRuntime::reload_module(&mut app.world, module_id, &m))
            .is_err()
    );
    assert!(app.world.is_alive(label_v1));
    assert_eq!(
        text_of(&app.world, label_v1).as_deref(),
        Some("Count: 0042")
    );

    // 2. Valid v2 reload preserves ModelSlotId + count=42, adds new `step` field, updates UI prefix.
    let v2 = build_counter_mirx("Total: ", true);
    VmRuntime::reload_module(&mut app.world, module_id, &load_mirx_mod(v2)).expect("reload v2");
    app.step();

    let slot_id_after = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(module_id)
        .unwrap()[0];
    assert_eq!(
        slot_id_before, slot_id_after,
        "ModelSlotId must remain stable across hot reload"
    );

    let step_val = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .get_model_slot(slot_id_after)
        .unwrap()
        .load_untracked(1)
        .expect("new field `step`");
    assert_eq!(step_val, Val::i32(5));

    let label_v2 = counter_label(&app.world, root);
    assert_eq!(
        text_of(&app.world, label_v2).as_deref(),
        Some("Total: 0042")
    );
}

#[test]
fn multi_app_isolation_zero_shared_state() {
    let bytes = build_counter_mirx("N=", false);
    let mut app_a = App::headless(160, 80);
    let mut app_b = App::headless(160, 80);
    let root_a = app_a.spawn_root().id();
    let root_b = app_b.spawn_root().id();

    let mod_a = VmRuntime::instantiate_module(&mut app_a.world, &load_mirx_mod(Rc::clone(&bytes)))
        .expect("load A");
    let mod_b =
        VmRuntime::instantiate_module(&mut app_b.world, &load_mirx_mod(bytes)).expect("load B");
    VmRuntime::mount(&mut app_a.world, root_a, mod_a, "mount_counter", &[]).expect("mount A");
    VmRuntime::mount(&mut app_b.world, root_b, mod_b, "mount_counter", &[]).expect("mount B");
    app_a.step();
    app_b.step();

    for _ in 0..7 {
        VmRuntime::call(&mut app_a.world, mod_a, FnId(1), &[]).expect("inc A");
    }
    flush_signal_dirty(&mut app_a.world);
    flush_signal_dirty(&mut app_b.world);

    let label_a = counter_label(&app_a.world, root_a);
    let label_b = counter_label(&app_b.world, root_b);
    assert_eq!(text_of(&app_a.world, label_a).as_deref(), Some("N=0007"));
    assert_eq!(text_of(&app_b.world, label_b).as_deref(), Some("N=0000"));
}

#[test]
fn copackaged_i18n_overlay_scoped_to_module_lifecycle() {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::BUNDLE_ASSETS);
    // Chunk 0 = MODULE, Chunk 1 = META (i18n overlay)
    b.add_bundle_asset(BundleAssetKind::I18n, "overlay_en", 1, 0);
    let mrvm = b.encode();

    let mut doc = mirx::Document::new();
    doc.push_module(mrvm).expect("push module");
    let meta = mirx::meta::Meta::from_entries(vec![mirx::meta::MetaEntry::text(
        "en-US:vm.hello",
        "Hello from MIRX",
    )]);
    doc.push_meta(&meta).expect("push meta");
    let mirx_bytes: Rc<[u8]> = Rc::from(
        doc.encode(&mirx::document::EncodeOptions::default())
            .expect("encode mirx"),
    );

    let mut app = App::headless(160, 80);
    app.world.insert_resource(I18n::new(Locale::EnUs));

    let module_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(mirx_bytes)).expect("load");
    assert_eq!(
        app.world
            .resource::<I18n>()
            .and_then(|i| i.translate("vm.hello")),
        Some("Hello from MIRX")
    );

    assert!(VmRuntime::unload(&mut app.world, module_id));
    assert_eq!(
        app.world
            .resource::<I18n>()
            .and_then(|i| i.translate("vm.hello")),
        None
    );
}

#[test]
fn result_enum_payload_and_string_slot_opcodes_have_zero_steady_state_allocs() {
    assert_eq!(core::mem::size_of::<Val>(), 8);
    assert!(Val::i32(5).is_ok());
    assert!(Val::wrap_err(Val::i32(404)).is_err());
    assert_eq!(Val::wrap_err(Val::i32(404)).unwrap_err(), Val::i32(404));
    let ep = Val::enum_payload(3, Val::u32(77)).unwrap();
    assert_eq!(ep.enum_discriminant().unwrap(), 3);
    assert_eq!(ep.enum_unwrap_payload().unwrap(), Val::u32(77));

    let mut b = ModuleBuilder::new();
    let init_s = b.add_str("hello");
    let next_s = b.add_str("world!");
    let c_init = b.add_const(Val::const_str(init_s));
    let c_next = b.add_const(Val::const_str(next_s));

    // fn 0: alloc_str() -> StringSlot("hello")
    let f_new = b.add_function(
        "alloc_str",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushConst, 0, c_init),
            Inst::op(Op::StrNew),
            Inst::op(Op::ReturnVal),
        ],
    );
    // fn 1: overwrite_and_check(slot) -> u32 (assigns "world!" in-place, checks Result + EnumPayload)
    let f_hot = b.add_function(
        "hot",
        FunctionFlags::NONE,
        1,
        1,
        8,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushConst, 0, c_next),
            Inst::op(Op::StrAssign),
            Inst::op(Op::StrLen),
            Inst::new(Op::MakeEnumPayload, 0, 2),
            Inst::op(Op::WrapErr),
            Inst::op(Op::UnwrapErr),
            Inst::op(Op::EnumUnwrapPayload),
            Inst::op(Op::ReturnVal),
        ],
    );

    let mut app = App::headless(120, 80);
    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");
    let slot_val = VmRuntime::call(&mut app.world, mod_id, FnId(f_new), &[]).expect("alloc_str");
    let slot_id = slot_val.as_string_slot().expect("string slot");

    // Warm up once
    let r0 = VmRuntime::call(&mut app.world, mod_id, FnId(f_hot), &[slot_val]).expect("warm");
    assert_eq!(r0.as_u32().unwrap(), 6);

    // Steady-state in-place StringSlot assign + StrLen + EnumPayload + Result wrap/unwrap = 0 allocs!
    let (r1, allocs) = count_allocs(|| {
        VmRuntime::call(&mut app.world, mod_id, FnId(f_hot), &[slot_val]).expect("hot")
    });
    assert_eq!(r1.as_u32().unwrap(), 6);
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .read_string_slot(slot_id),
        Some("world!")
    );
    assert_eq!(
        allocs, 0,
        "steady-state StringSlot + Result + EnumPayload execution must do 0 heap allocations"
    );
}

#[test]
fn module_package_bundles_mrvm_and_mirx_assets_independently_of_mircc() {
    use mirvm::{ModulePackage, inspect_mirx, inspect_mrvm};

    let mut b = ModuleBuilder::new()
        .with_module_name("pkg_standalone")
        .with_capabilities(CapabilityMask::MODELS);
    let c42 = b.add_const(Val::i32(42));
    let f = b.add_function(
        "answer",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::new(Op::PushConst, 0, c42), Inst::op(Op::ReturnVal)],
    );
    let raw_mrvm = b.encode();

    // 1. Inspect raw MRVM directly
    let raw_report = inspect_mrvm(&raw_mrvm).expect("inspect raw mrvm");
    assert_eq!(raw_report.module_bytes, raw_mrvm.len());
    assert_eq!(raw_report.instruction_count, 2);
    assert!(
        raw_report
            .section_bytes
            .contains(&(mirvm::format::SectionKind::Code, 8))
    );
    assert_eq!(raw_report.module_name.as_deref(), Some("pkg_standalone"));
    assert_eq!(raw_report.bundle_asset_count, 0);

    // 2. Package raw MRVM alone -> primary MODULE chunk
    let plain_mirx = ModulePackage::new(raw_mrvm.clone())
        .encode_mirx()
        .expect("package plain mirx");
    let plain_reader = mirx::Reader::open(&plain_mirx).expect("open plain mirx");
    assert_eq!(
        plain_reader
            .primary()
            .expect("primary")
            .map(|c| c.chunk_type()),
        Some(mirx::ChunkType::MODULE)
    );

    // 3. Package raw MRVM + Font (decoded via mirx::font::Font::from_mirx) + Image + i18n
    let font_bytes = include_bytes!("../../src/render/font/assets/default.mirx");
    let font = mirx::font::Font::from_mirx(font_bytes).expect("Font::from_mirx");
    let bundled_mirx = ModulePackage::new(raw_mrvm)
        .with_i18n(Locale::EnUs, "pkg.title", "Standalone Bundle")
        .with_font("pkg_font", 8, font)
        .with_image_rgba("pkg_img", 2, 2, vec![0xee; 2 * 2 * 4])
        .encode_mirx()
        .expect("package bundled mirx");

    let bundled_report = inspect_mirx(&bundled_mirx).expect("inspect bundled mirx");
    assert!(bundled_report.module_bytes > raw_report.module_bytes);
    assert!(bundled_report.module_bytes < bundled_mirx.len());
    assert_eq!(
        bundled_report.instruction_count,
        raw_report.instruction_count
    );
    assert_eq!(
        bundled_report.module_name.as_deref(),
        Some("pkg_standalone")
    );
    assert_eq!(bundled_report.bundle_asset_count, 3);
    assert_ne!(
        bundled_report.capabilities.0 & CapabilityMask::BUNDLE_ASSETS.0,
        0
    );

    // 4. Load and execute bundled .mirx in VmRuntime — bytecode & assets both intact!
    let mut app = App::headless(120, 80);
    let mod_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(Rc::from(bundled_mirx)))
            .expect("instantiate bundled mirx");
    let res = VmRuntime::call(&mut app.world, mod_id, FnId(f), &[]).expect("call answer");
    assert_eq!(res.as_i32(), Ok(42));
}

fn load_mirx_mod(bytes: Rc<[u8]>) -> mirvm::Module {
    mirvm::Module::from_mirx(bytes).expect("valid mirx module")
}
