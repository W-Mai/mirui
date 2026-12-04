#![cfg(feature = "std")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::i18n::{I18n, Locale};
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::Entity;
use mirui::types::{Dimension, Fixed};
use mirui::ui::widgets::Text;
use mirui::ui::{Children, ComputedRect, IdMap, Style};
use mirui_schema::event::EventId;
use mirui_schema::prop::PropId;
use mirui_schema::widget::WidgetId;
use mirvm::error::{VerifyError, VmError};
use mirvm::format::{
    BlueprintOp, BundleAssetKind, CapabilityMask, ExportKind, FormatPart, FunctionFlags, Inst,
    ModelFieldSchema, ModuleBuilder, Op, VerifyLimits, verify_module,
};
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

fn build_counter_mirx(prefix: &str, extra_step_field: bool) -> Rc<[u8]> {
    let mut b = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::MODELS));
    let mut fields = vec![("count", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0))];
    if extra_step_field {
        fields.push(("step", ModelFieldSchema::FLAG_OBSERVED, Val::i32(5)));
    }
    b.add_model("Counter", false, &fields);

    let prefix_str = b.add_str(prefix);
    let label_id_str = b.add_str("counter_label");
    let btn_id_str = b.add_str("inc_btn");
    let btn_text_str = b.add_str("+1");
    let fmt_idx = b.add_format_spec(vec![
        FormatPart::Literal {
            str_idx: prefix_str,
        },
        FormatPart::arg_padded(0, 4),
    ]);

    // fn 0: render_label() -> ScratchStr("Count: {:04}")
    let render_fn = b.add_function(
        "render_label",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::ModelLoadField, 0xff, 0),
            Inst::new(Op::FormatToScratch, 1, fmt_idx),
            Inst::op(Op::ReturnVal),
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
            Inst::op(Op::Add),
            Inst::new(Op::ModelStoreField, 0xff, 0),
            Inst::new(Op::ModelCommit, 0xff, 0),
            Inst::op(Op::Return),
        ],
    );

    let bp_idx = b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::SetGapPx { gap_px: 4 },
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Text as u16,
        },
        BlueprintOp::SetNamedId {
            str_idx: label_id_str,
        },
        BlueprintOp::BindReactiveText {
            fn_idx: render_fn,
            capacity: 32,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Button as u16,
        },
        BlueprintOp::SetNamedId {
            str_idx: btn_id_str,
        },
        BlueprintOp::SetStaticText {
            str_idx: btn_text_str,
            capacity: 8,
        },
        BlueprintOp::BindEvent {
            event_id: EventId::Tap as u16,
            captures: None,
            fn_idx: tap_fn,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    // fn 2: mount_counter(parent: Entity) -> Entity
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
        scratch
            .write_fixed_formatted(
                Fixed::from_f32(1.5),
                0,
                FormatPart::encode_precision(Some(2)) | FormatPart::FMT_SIGN_PLUS,
            )
            .unwrap();
        scratch.push_str_bounded(" ").unwrap();
        scratch
            .write_u32_formatted(
                0x2a,
                4,
                FormatPart::FMT_ZERO_PAD | FormatPart::FMT_KIND_UPPER_HEX,
            )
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
fn end_to_end_counter_mirx_reactive_and_zero_hot_alloc() {
    let mirx_bytes = build_counter_mirx("Count: ", false);
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();

    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(mirx_bytes))
        .expect("load mirx");
    VmRuntime::mount(&mut app.world, root, module_id, "mount_counter", &[]).expect("mount");
    app.step();

    let label = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("counter_label"))
        .expect("counter_label mounted");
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
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
    let panel_name = b.add_str("panel");
    let bar_name = b.add_str("half_bar");
    let w200 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(200)));
    let h100 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(100)));
    let h20 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(20)));
    let half = b.add_const(Val::fixed(Fixed::from_int(2)));

    // fn 0: half_width() -> Dimension::Px(panel.width / 2)
    let calc_fn = b.add_function(
        "half_width",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::LoadLayoutValue, 0, 0),
            Inst::new(Op::PushConst, 0, half),
            Inst::op(Op::FixedDiv),
            Inst::op(Op::MakeDimensionPx),
            Inst::op(Op::ReturnVal),
        ],
    );

    let bp = b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::SetNamedId {
            str_idx: panel_name,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w200,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h100,
        },
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::SetNamedId { str_idx: bar_name },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h20,
        },
        BlueprintOp::BindResponsiveProp {
            prop_id: PropId::Width as u16,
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
    app.step();
    app.step();

    let bar = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("half_bar"))
        .expect("half_bar entity");
    let width = app.world.get::<Style>(bar).map(|s| s.layout.width);
    assert_eq!(width, Some(Dimension::px(100)));
    let computed_w = app.world.get::<ComputedRect>(bar).map(|r| r.0.w);
    assert_eq!(computed_w, Some(Fixed::from_int(100)));
}

#[test]
fn lazy_list_create_cell_spawns_via_mirvm() {
    let mut b = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
    let list_name = b.add_str("vm_list");
    let cell_prefix = b.add_str("Row ");
    let items_const = b.add_const(Val::u32(3));
    let extent_const = b.add_const(Val::fixed(Fixed::from_int(24)));
    let w200 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(200)));
    let h120 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(120)));
    let h24 = b.add_const(Val::dimension_px_fixed(Fixed::from_int(24)));
    let fmt_idx = b.add_format_spec(vec![
        FormatPart::Literal {
            str_idx: cell_prefix,
        },
        FormatPart::arg_padded(0, 0),
    ]);

    // Blueprint 0: a single cell (Text with height 24)
    let cell_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Text as u16,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h24,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    // fn 0: create_cell(parent: Entity) -> Entity
    let create_cell_fn = b.add_function(
        "create_cell",
        FunctionFlags::NONE,
        1,
        2,
        6,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, cell_bp),
            Inst::op(Op::Dup),
            Inst::new(Op::StoreLocal, 1, 0),
            Inst::new(Op::LoadEventField, 0, 0),
            Inst::new(Op::FormatToScratch, 1, fmt_idx),
            Inst::op(Op::ApplyTextScratch),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::op(Op::ReturnVal),
        ],
    );

    // Blueprint 1: LazyList with 3 items and CreateCell bound
    let list_bp = b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::LazyList as u16,
        },
        BlueprintOp::SetNamedId { str_idx: list_name },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: w200,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: h120,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::LazyListItems as u16,
            const_idx: items_const,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::LazyListExtent as u16,
            const_idx: extent_const,
        },
        BlueprintOp::BindCreateCell {
            fn_idx: create_cell_fn,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);

    let compose_fn = b.add_function(
        "mount_list",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, list_bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    b.add_export(ExportKind::Compose, "mount_list", compose_fn, 0);

    let mirx_bytes: Rc<[u8]> = Rc::from(b.encode_mirx().expect("encode"));
    let mut app = App::headless(240, 160);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let module_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(mirx_bytes)).expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "mount_list", &[]).expect("mount");
    app.step();
    app.step();

    let list_entity = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("vm_list"))
        .expect("vm_list entity");
    let children: Vec<Entity> = app
        .world
        .get::<Children>(list_entity)
        .map(|c| c.0.clone())
        .unwrap_or_default();
    assert_eq!(
        children.len(),
        3,
        "LazyList must materialize 3 cells via mirvm"
    );
    let texts: Vec<String> = children
        .iter()
        .filter_map(|&e| text_of(&app.world, e))
        .collect();
    assert_eq!(texts, vec!["Row 0", "Row 1", "Row 2"]);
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

    let label_v1 = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("counter_label"))
        .expect("label v1");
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

    let label_v2 = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("counter_label"))
        .expect("label v2");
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

    let label_a = app_a
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("counter_label")
        .unwrap();
    let label_b = app_b
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("counter_label")
        .unwrap();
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
fn custom_plugin_widget_prop_and_event_via_registry_without_builtins() {
    use mirui_schema::extension::EXTENSION_ID_BASE;
    use mirui_schema::widget::DefaultDirection;
    use mirvm::linker::{EventBindTarget, spawn_widget_entity};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CustomGauge(i32);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CustomEventBound(u16);

    const CUSTOM_WIDGET_ID: u16 = EXTENSION_ID_BASE + 1;
    const CUSTOM_PROP_ID: u16 = EXTENSION_ID_BASE + 1;
    const CUSTOM_EVENT_ID: u16 = EXTENSION_ID_BASE + 1;

    fn spawn_custom_gauge(
        world: &mut mirui::ecs::World,
        parent: Entity,
    ) -> Result<Entity, VmError> {
        Ok(spawn_widget_entity(
            world,
            parent,
            DefaultDirection::Column,
            false,
            false,
            |world, e| {
                world.insert(e, CustomGauge(0));
            },
        ))
    }

    fn apply_custom_prop(
        world: &mut mirui::ecs::World,
        entity: Entity,
        val: Val,
        _view: mirvm::format::ModuleView<'_>,
        _arena: &TempArena,
        _scratch: &ScratchBuf,
    ) -> Result<(), VmError> {
        let v = val.as_i32()?;
        if let Some(g) = world.get_mut::<CustomGauge>(entity) {
            g.0 = v;
        }
        Ok(())
    }

    fn bind_custom_event(
        world: &mut mirui::ecs::World,
        entity: Entity,
        target: EventBindTarget,
    ) -> Result<(), VmError> {
        world.insert(entity, CustomEventBound(target.fn_id.0));
        Ok(())
    }

    // Build a module that spawns a built-in Button (must fail on VmRuntime::empty()).
    let mut b_builtin = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
    let bp_btn = b_builtin.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Button as u16,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let fn_btn = b_builtin.add_function(
        "mount_btn",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp_btn),
            Inst::op(Op::ReturnVal),
        ],
    );
    b_builtin.add_export(ExportKind::Compose, "mount_btn", fn_btn, 0);

    // Build a module using ONLY extension widget + extension prop + extension event!
    let mut b_ext = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
    let gauge_id_str = b_ext.add_str("ext_gauge");
    let c42 = b_ext.add_const(Val::i32(42));
    let on_custom = b_ext.add_function(
        "on_custom",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::op(Op::Return)],
    );
    let bp_ext = b_ext.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: CUSTOM_WIDGET_ID,
        },
        BlueprintOp::SetNamedId {
            str_idx: gauge_id_str,
        },
        BlueprintOp::SetConstProp {
            prop_id: CUSTOM_PROP_ID,
            const_idx: c42,
        },
        BlueprintOp::BindEvent {
            event_id: CUSTOM_EVENT_ID,
            captures: None,
            fn_idx: on_custom,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let fn_ext = b_ext.add_function(
        "mount_ext",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, bp_ext),
            Inst::op(Op::ReturnVal),
        ],
    );
    b_ext.add_export(ExportKind::Compose, "mount_ext", fn_ext, 0);

    // Install VmRuntime::empty() (ZERO built-in widgets or events!) and register only the custom plugin.
    let mut app = App::headless(160, 80);
    let root = app.spawn_root().id();
    let mut rt = VmRuntime::empty();
    rt.registry
        .register_widget(CUSTOM_WIDGET_ID, spawn_custom_gauge);
    rt.registry
        .register_prop_applier(CUSTOM_PROP_ID, apply_custom_prop);
    rt.registry
        .register_event_binder(CUSTOM_EVENT_ID, bind_custom_event);
    app.world.insert_resource(rt);

    // Built-in Button MUST be rejected when builtins are not registered.
    let mod_btn = VmRuntime::instantiate_module(
        &mut app.world,
        &load_mirx_mod(Rc::from(b_builtin.encode_mirx().unwrap())),
    )
    .unwrap();
    let err = VmRuntime::mount(&mut app.world, root, mod_btn, "mount_btn", &[]).unwrap_err();
    assert_eq!(
        err,
        VmError::UnsupportedWidget {
            widget_id: WidgetId::Button as u16
        }
    );

    // Custom extension widget + prop + event work end-to-end with zero builtins!
    let mod_ext = VmRuntime::instantiate_module(
        &mut app.world,
        &load_mirx_mod(Rc::from(b_ext.encode_mirx().unwrap())),
    )
    .unwrap();
    VmRuntime::mount(&mut app.world, root, mod_ext, "mount_ext", &[]).expect("mount custom ext");

    let gauge = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("ext_gauge"))
        .expect("ext_gauge entity");
    assert_eq!(app.world.get::<CustomGauge>(gauge), Some(&CustomGauge(42)));
    assert_eq!(
        app.world.get::<CustomEventBound>(gauge),
        Some(&CustomEventBound(on_custom))
    );
}

#[test]
fn signal_and_option_opcodes_have_zero_steady_state_allocs() {
    assert_eq!(core::mem::size_of::<Val>(), 8);
    assert!(Val::NONE.is_none());
    assert!(!Val::NONE.is_some());
    assert!(Val::i32(7).is_some());

    let mut b = ModuleBuilder::new();
    // fn 0: make_sig() -> Signal(None)
    let make_fn = b.add_function(
        "make_sig",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::op(Op::PushNone),
            Inst::op(Op::SignalNew),
            Inst::op(Op::ReturnVal),
        ],
    );
    // fn 1: step(sig) -> i32 (if sig.get().is_none() { sig.set(10); 10 } else { sig.set(None); -1 })
    let step_fn = b.add_function(
        "step",
        FunctionFlags::NONE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::SignalGet, 1, 0),
            Inst::op(Op::IsNone),
            Inst::new(Op::JumpIfFalse, 0, 9),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 10),
            Inst::op(Op::SignalSet),
            Inst::new(Op::PushSmallI32, 0, 10),
            Inst::op(Op::ReturnVal),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::PushNone),
            Inst::op(Op::SignalSet),
            Inst::new(Op::PushSmallI32, 0, (-1i16) as u16),
            Inst::op(Op::ReturnVal),
        ],
    );

    let mut app = App::headless(120, 80);
    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(b.encode())).expect("load");
    let sig = VmRuntime::call(&mut app.world, mod_id, FnId(make_fn), &[]).expect("make_sig");
    assert!(sig.as_signal_slot().is_ok());

    // Warm up once
    let r0 = VmRuntime::call(&mut app.world, mod_id, FnId(step_fn), &[sig]).expect("step 0");
    assert_eq!(r0.as_i32().unwrap(), 10);

    // Steady-state SignalGet/SignalSet + Option IsNone/PushNone MUST allocate 0 bytes!
    let (r1, allocs1) = count_allocs(|| {
        VmRuntime::call(&mut app.world, mod_id, FnId(step_fn), &[sig]).expect("step 1")
    });
    let (r2, allocs2) = count_allocs(|| {
        VmRuntime::call(&mut app.world, mod_id, FnId(step_fn), &[sig]).expect("step 2")
    });
    assert_eq!(r1.as_i32().unwrap(), -1);
    assert_eq!(r2.as_i32().unwrap(), 10);
    assert_eq!(
        (allocs1, allocs2),
        (0, 0),
        "steady-state Signal + Option VM execution must do 0 heap allocations"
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

#[test]
fn vm_animation_retargets_without_allocations_and_recovers_from_scope_traps() {
    use mirui::anim::{AnimValue, PropertyAnimationPool};
    use mirui::ecs::DeltaTimeMs;
    use mirui_schema::anim::{AnimSlot, AnimTransitionSpec};

    let mut builder = ModuleBuilder::new()
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::MODELS));
    builder.add_model(
        "Card",
        false,
        &[("radius", ModelFieldSchema::FLAG_OBSERVED, Val::i32(4))],
    );
    let read = builder.add_function(
        "radius",
        FunctionFlags::EFFECT,
        0,
        0,
        1,
        vec![
            Inst::new(Op::ModelLoadField, 0xff, 0),
            Inst::op(Op::ReturnVal),
        ],
    );
    let set = builder.add_function(
        "set_radius",
        FunctionFlags::NONE,
        1,
        1,
        1,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::ModelStoreField, 0xff, 0),
            Inst::new(Op::ModelCommit, 0xff, 0),
            Inst::op(Op::Return),
        ],
    );
    let exhausted = builder.add_function(
        "exhausted",
        FunctionFlags::NONE,
        0,
        0,
        0,
        vec![Inst::op(Op::PushAnimOverride), Inst::new(Op::Jump, 0, 1)],
    );
    let trapped = builder.add_function(
        "trapped",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![
            Inst::op(Op::PushAnimOverride),
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::PushSmallI32, 0, 0),
            Inst::op(Op::Div),
            Inst::op(Op::PopAnimOverride),
            Inst::op(Op::ReturnVal),
        ],
    );
    let blueprint = builder.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::View as u16,
        },
        BlueprintOp::SetAnimSlot {
            slot: AnimSlot::BorderRadius as u8,
            kind_or_ease: AnimTransitionSpec::SPRING,
            duration_ms: 200,
            param_raw: 0,
            is_ui_layer: true,
        },
        BlueprintOp::BindReactiveProp {
            prop_id: PropId::BorderRadius as u16,
            fn_idx: read,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    builder.add_function(
        "card",
        FunctionFlags::COMPOSE,
        1,
        1,
        1,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, blueprint),
            Inst::op(Op::ReturnVal),
        ],
    );
    let mut app = App::headless(64, 64);
    app.with_default_systems();
    let root = app.spawn_root().id();
    app.world.insert_resource(DeltaTimeMs(16));
    let module = mirvm::Module::from_mrvm(builder.encode()).unwrap();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, module_id, "card", &[]).unwrap();
    let card = app.world.get::<Children>(root).unwrap().0[0];
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&app.world, card, AnimSlot::BorderRadius),
        Some(AnimValue::Fixed(Fixed::from_int(4))),
    );
    assert!(matches!(
        VmRuntime::call(&mut app.world, module_id, FnId(exhausted), &[]),
        Err(VmError::OutOfFuel)
    ));
    assert!(VmRuntime::call(&mut app.world, module_id, FnId(trapped), &[]).is_err());
    let update = |world: &mut mirui::ecs::World, value| {
        VmRuntime::call(world, module_id, FnId(set), &[Val::i32(value)]).unwrap();
        flush_signal_dirty(world);
        PropertyAnimationPool::advance(world);
        assert!(
            world
                .resource::<PropertyAnimationPool>()
                .unwrap()
                .has_tracks_for(card)
        );
    };
    update(&mut app.world, 20);
    update(&mut app.world, 6);
    let (_, allocations) = count_allocs(|| {
        for value in [20, 8, 18, 9].into_iter().cycle().take(48) {
            update(&mut app.world, value);
        }
    });
    assert_eq!(allocations, 0);
}
