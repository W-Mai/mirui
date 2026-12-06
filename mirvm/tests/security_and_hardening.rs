#![cfg(feature = "std")]

use std::cell::Cell;
use std::rc::Rc;
use std::task::Poll;

use mirui::app::App;
use mirui::core::resource::{FormatMatch, LoadContext, LoadError, LoadInput, Loader};
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::widgets::Text;
use mirui::ui::{Children, IdMap};
use mirui_schema::event::EventId;
use mirui_schema::prop::PropId;
use mirui_schema::widget::WidgetId;
use mirvm::error::{VerifyError, VmError};
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, ImportKind, Inst, ModelSchema,
    ModuleBuilder, Op, VerifyLimits, verify_module,
};
use mirvm::linker::HostComposeBridge;
use mirvm::runtime::{FnId, MirvmAppExt, VmRuntime};
use mirvm::val::{HandleKind, Val};
use mirvm::{Module, ModuleBytes, ModulePackage, ModuleResourcesPlugin, mount, try_mount};

fn pack_mirx(mrvm: Vec<u8>) -> Vec<u8> {
    ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx")
}

fn load_mrvm_mod(mrvm: Vec<u8>) -> Module {
    Module::from_mirx(pack_mirx(mrvm)).expect("valid mirx module")
}

fn patch_crc(bytes: &mut [u8]) {
    let payload_len = bytes.len() - 4;
    let mut crc = 0xffff_ffffu32;
    for &b in &bytes[..payload_len] {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    crc = !crc;
    bytes[payload_len..].copy_from_slice(&crc.to_le_bytes());
}

fn collect_all_texts(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some(text) = world.get::<Text>(e) {
            out.push(text.resolve(None).into_owned());
        }
        if let Some(children) = world.get::<Children>(e) {
            for &c in children.0.iter().rev() {
                stack.push(c);
            }
        }
    }
    out
}

#[test]
fn verifier_rejects_forged_entity_and_handle_constants_and_model_defaults() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };

    // Forged Entity in ConstPool
    let mut b = ModuleBuilder::new();
    b.add_const(Val::entity(7, 3));
    b.add_function(
        "noop",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::op(Op::Return)],
    );
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::InvalidConst { .. })
    ));

    // Forged Handle in ConstPool
    let mut b = ModuleBuilder::new();
    b.add_const(Val::handle(HandleKind::Signal, 42));
    b.add_function(
        "noop",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::op(Op::Return)],
    );
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::InvalidConst { .. })
    ));

    // Forged Entity wrapped inside Err(...) in ConstPool
    let mut b = ModuleBuilder::new();
    b.add_const(Val::wrap_err(Val::entity(1, 0)));
    b.add_function(
        "noop",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::op(Op::Return)],
    );
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::InvalidConst { .. })
    ));

    // Forged Entity in ModelFieldSchema default_val
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::MODELS);
    b.add_model("Evil", false, &[("target", 0, Val::entity(9, 1))]);
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::InvalidModelField { .. })
    ));

    // A Model initialiser must name a function without parameters or results.
    for (arity, init) in [(0, 1), (1, 0)] {
        let mut b = ModuleBuilder::new();
        b.set_capabilities(CapabilityMask::MODELS);
        let model = b.add_model("Counter", false, &[("n", 0, Val::i32(0))]);
        b.add_function(
            "init",
            FunctionFlags::NONE,
            arity,
            arity,
            4,
            vec![Inst::op(Op::Return)],
        );
        b.set_model_init(model, init);
        assert!(matches!(
            verify_module(&b.encode(), &limits),
            Err(VerifyError::InvalidModelInit { model_index: 0 })
        ));
    }

    // Owned models: present, owned once, acyclic and shallow.
    let chain = |depth: usize, edges: &dyn Fn(usize) -> Vec<u16>| {
        let mut b = ModuleBuilder::new();
        b.set_capabilities(CapabilityMask::MODELS);
        for i in 0..depth {
            b.add_model(&format!("M{i}"), false, &[]);
        }
        for i in 0..depth {
            b.set_model_children(i as u16, edges(i));
        }
        verify_module(&b.encode(), &limits).map(|_| ())
    };
    let deepest = mirui::core::model::DYN_MAX_DEPTH;
    let linked = |n: usize| {
        move |i: usize| {
            if i + 1 < n {
                vec![i as u16 + 1]
            } else {
                vec![]
            }
        }
    };
    // Owned lists: any number of models may list one, and list edges count
    // toward cycles and depth like owned instances.
    let list = ModelSchema::CHILD_LIST;
    let listed = |n: usize| {
        move |i: usize| {
            if i + 1 < n {
                vec![list | (i as u16 + 1)]
            } else {
                vec![]
            }
        }
    };
    assert!(chain(deepest + 1, &linked(deepest + 1)).is_ok());
    assert!(chain(deepest + 1, &listed(deepest + 1)).is_ok());
    assert!(chain(3, &|i| if i < 2 { vec![list | 2] } else { vec![] }).is_ok());
    assert!(chain(2, &|i| if i == 0 { vec![1, list | 1] } else { vec![] }).is_ok());
    for bad in [
        chain(deepest + 2, &linked(deepest + 2)),
        chain(deepest + 2, &listed(deepest + 2)),
        chain(2, &|i| vec![1 - i as u16]),
        chain(2, &|i| vec![list | (1 - i as u16)]),
        chain(1, &|_| vec![list]),
        chain(3, &|i| if i < 2 { vec![2] } else { vec![] }),
        chain(1, &|_| vec![7]),
        chain(1, &|_| vec![list | 7]),
    ] {
        assert!(
            matches!(bad, Err(VerifyError::InvalidModelChild { .. })),
            "{bad:?}"
        );
    }
}

#[test]
fn verifier_derives_and_enforces_capability_mask() {
    let all_limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };

    // Module has a model, but header claims CapabilityMask::NONE -> rejected!
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::NONE);
    b.add_model("M", false, &[("count", 1, Val::i32(0))]);
    assert!(matches!(
        verify_module(&b.encode(), &all_limits),
        Err(VerifyError::CapabilityDenied { .. })
    ));

    // Module declares MODELS, but host policy disallows MODELS -> rejected!
    b.set_capabilities(CapabilityMask::MODELS);
    let bytes = b.encode();
    assert!(verify_module(&bytes, &all_limits).is_ok());
    let no_models_limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::UI_TREE,
        ..VerifyLimits::default()
    };
    assert!(matches!(
        verify_module(&bytes, &no_models_limits),
        Err(VerifyError::CapabilityDenied { .. })
    ));
}

#[test]
fn verifier_rejects_crc_overlap_duplicate_sections_and_unaligned_tables() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };

    // Build a valid base module with ConstPool + Functions sections
    let mut b = ModuleBuilder::new();
    b.add_const(Val::i32(7));
    b.add_function(
        "f",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::op(Op::Return)],
    );
    let valid = b.encode();
    assert!(verify_module(&valid, &limits).is_ok());

    // Header is 24 bytes; section directory entries are [kind:u16, flags:u16, offset:u32, len:u32] (12 bytes each)
    const HEADER_LEN: usize = 24;
    let sec0_len = u32::from_le_bytes(valid[HEADER_LEN + 8..HEADER_LEN + 12].try_into().unwrap());

    // 1. Section extending into trailing 4-byte CRC -> SectionOutOfBounds
    let mut crc_overlap = valid.clone();
    crc_overlap[HEADER_LEN + 8..HEADER_LEN + 12].copy_from_slice(&(sec0_len + 4096).to_le_bytes());
    patch_crc(&mut crc_overlap);
    assert!(matches!(
        verify_module(&crc_overlap, &limits),
        Err(VerifyError::SectionOutOfBounds { .. })
    ));

    // 2. Duplicate section kind -> DuplicateSection
    let mut dup_sec = valid.clone();
    let kind0 = [dup_sec[HEADER_LEN], dup_sec[HEADER_LEN + 1]];
    dup_sec[HEADER_LEN + 12] = kind0[0];
    dup_sec[HEADER_LEN + 13] = kind0[1];
    patch_crc(&mut dup_sec);
    assert!(matches!(
        verify_module(&dup_sec, &limits),
        Err(VerifyError::DuplicateSection { .. })
    ));

    // 3. Unaligned ConstPool section length -> InvalidSectionTable
    let sec_count = u16::from_le_bytes(valid[20..22].try_into().unwrap()) as usize;
    let mut unaligned = valid;
    let mut found_const = false;
    for i in 0..sec_count {
        let base = HEADER_LEN + i * 12;
        let kind = u16::from_le_bytes(unaligned[base..base + 2].try_into().unwrap());
        if kind == 2 {
            let len = u32::from_le_bytes(unaligned[base + 8..base + 12].try_into().unwrap());
            assert!(len >= 8);
            unaligned[base + 8..base + 12].copy_from_slice(&(len - 1).to_le_bytes());
            found_const = true;
            break;
        }
    }
    assert!(found_const);
    patch_crc(&mut unaligned);
    assert_eq!(
        verify_module(&unaligned, &limits).unwrap_err(),
        VerifyError::InvalidSectionTable
    );
}

#[test]
fn verifier_rejects_blueprint_root_mutation_unbalanced_depth_cycles_and_limits() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };

    // 1. Mutating root at depth == 0 (SetConstProp before SpawnWidget) -> InvalidBlueprint
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::UI_TREE);
    let c = b.add_const(Val::i32(10));
    b.add_blueprint(vec![
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: c,
        },
        BlueprintOp::End,
    ]);
    assert_eq!(
        verify_module(&b.encode(), &limits).unwrap_err(),
        VerifyError::InvalidBlueprint
    );

    // 2. Unbalanced SpawnWidget without PopWidget -> InvalidBlueprint
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::UI_TREE);
    b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::End,
    ]);
    assert_eq!(
        verify_module(&b.encode(), &limits).unwrap_err(),
        VerifyError::InvalidBlueprint
    );

    // 3. Self-referential BindReactiveWalk cycle -> BlueprintCycle
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::UI_TREE);
    let count_fn = b.add_function(
        "cnt",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::new(Op::PushSmallI32, 0, 1), Inst::op(Op::ReturnVal)],
    );
    b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::BindReactiveWalk {
            count_fn_idx: count_fn,
            item_bp_idx: 0,
            var_arg_idx: 0,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::BlueprintCycle { .. })
    ));

    // 3b. A list walk is a blueprint edge too: a self-referential one is a
    // cycle, and its row argument must be a compose argument.
    let list_walk = |item_bp_idx: u16, var_arg_idx: u8| {
        let mut b = ModuleBuilder::new();
        b.set_capabilities(CapabilityMask::UI_TREE);
        let owner_fn = b.add_function(
            "owner",
            FunctionFlags::NONE,
            0,
            0,
            1,
            vec![Inst::new(Op::PushSmallI32, 0, 0), Inst::op(Op::ReturnVal)],
        );
        b.add_blueprint(vec![
            BlueprintOp::SpawnWidget {
                widget_id: WidgetId::Column as u16,
            },
            BlueprintOp::BindListWalk {
                owner_fn_idx: owner_fn,
                list: 0,
                item_bp_idx,
                var_arg_idx,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        verify_module(&b.encode(), &limits).map(|_| ())
    };
    assert!(matches!(
        list_walk(0, 0),
        Err(VerifyError::BlueprintCycle { .. })
    ));
    assert_eq!(list_walk(0, 8), Err(VerifyError::InvalidBlueprint));
    assert_eq!(list_walk(1, 0), Err(VerifyError::InvalidBlueprint));

    // 4. Text capacity exceeding VerifyLimits.max_text_capacity -> LimitExceeded
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::UI_TREE);
    let s = b.add_str("hello");
    b.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Text as u16,
        },
        BlueprintOp::SetStaticText {
            str_idx: s,
            capacity: 16384,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    assert_eq!(
        verify_module(&b.encode(), &limits).unwrap_err(),
        VerifyError::LimitExceeded("text capacity")
    );

    // 5. Static stack underflow caught by CFG verifier -> StackUnderflow
    let mut b = ModuleBuilder::new();
    b.add_function(
        "underflow",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::op(Op::Pop), Inst::op(Op::Return)],
    );
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::StackUnderflow { .. })
    ));

    // 6. Static stack overflow beyond declared max_stack -> StackOverflow
    let mut b = ModuleBuilder::new();
    b.add_function(
        "overflow",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::new(Op::PushSmallI32, 0, 2),
            Inst::new(Op::PushSmallI32, 0, 3),
            Inst::op(Op::ReturnVal),
        ],
    );
    assert!(matches!(
        verify_module(&b.encode(), &limits),
        Err(VerifyError::StackOverflow { .. })
    ));
}

#[test]
fn runtime_enforces_cross_module_isolation_and_resource_caps() {
    // Module A creates a signal and a string slot and returns their handles.
    let mut ba = ModuleBuilder::new();
    ba.set_module_name("mod_a");
    let sidx = ba.add_str("secret_a");
    let c_str = ba.add_const(Val::const_str(sidx));
    let mk_sig = ba.add_function(
        "mk_sig",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushSmallI32, 0, 99),
            Inst::op(Op::SignalNew),
            Inst::op(Op::ReturnVal),
        ],
    );
    let mk_str = ba.add_function(
        "mk_str",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushConst, 0, c_str),
            Inst::op(Op::StrNew),
            Inst::op(Op::ReturnVal),
        ],
    );

    // Module B attempts to read A's signal, mutate A's string, and mutate a host entity!
    let mut bb = ModuleBuilder::new();
    bb.set_module_name("mod_b");
    bb.set_capabilities(CapabilityMask::UI_TREE);
    let steal_sig = bb.add_function(
        "steal_sig",
        FunctionFlags::NONE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::SignalGet),
            Inst::op(Op::ReturnVal),
        ],
    );
    let steal_str = bb.add_function(
        "steal_str",
        FunctionFlags::NONE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::op(Op::StrClear),
            Inst::op(Op::Return),
        ],
    );
    let spam_sig = bb.add_function(
        "spam_sig",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushSmallI32, 0, 1),
            Inst::op(Op::SignalNew),
            Inst::op(Op::ReturnVal),
        ],
    );
    let hijack_entity = bb.add_function(
        "hijack_entity",
        FunctionFlags::NONE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::PushSmallI32, 0, 123),
            Inst::new(Op::ApplyProp, 0, PropId::Width as u16),
            Inst::op(Op::Return),
        ],
    );

    let mut app = App::headless(160, 80);
    let host_root = app.spawn_root().id();
    let mod_a = app
        .load_module(&load_mrvm_mod(ba.encode()))
        .expect("load A")
        .id();
    let mod_b = app
        .load_module(&load_mrvm_mod(bb.encode()))
        .expect("load B")
        .id();

    let sig_a = VmRuntime::call(&mut app.world, mod_a, FnId(mk_sig), &[]).expect("mk_sig A");
    let str_a = VmRuntime::call(&mut app.world, mod_a, FnId(mk_str), &[]).expect("mk_str A");

    // Cross-module SignalGet rejected!
    assert!(
        VmRuntime::call(&mut app.world, mod_b, FnId(steal_sig), &[sig_a]).is_err(),
        "cross-module SignalGet must fail"
    );
    // Cross-module StrClear rejected!
    assert!(
        VmRuntime::call(&mut app.world, mod_b, FnId(steal_str), &[str_a]).is_err(),
        "cross-module StrClear must fail"
    );
    // Mutating host-owned entity via ApplyProp rejected!
    assert_eq!(
        VmRuntime::call(
            &mut app.world,
            mod_b,
            FnId(hijack_entity),
            &[Val::from_entity(host_root)]
        ),
        Err(VmError::InvalidEntity)
    );

    // Per-module signal cap enforced (ResourceLimitExceeded after max_signal_slots_per_module)
    let limit = VerifyLimits::default().max_signal_slots_per_module as usize;
    for _ in 0..limit {
        VmRuntime::call(&mut app.world, mod_b, FnId(spam_sig), &[]).expect("within cap");
    }
    assert_eq!(
        VmRuntime::call(&mut app.world, mod_b, FnId(spam_sig), &[]),
        Err(VmError::ResourceLimitExceeded)
    );
}

#[test]
fn runtime_fixed_arithmetic_wraps_without_panicking_and_nested_host_recursion_hits_depth_cap() {
    // 1. Fixed overflow / negation of i32::MIN must wrap cleanly (no panic in debug builds!)
    let mut b = ModuleBuilder::new();
    let c_min = b.add_const(Val::fixed(Fixed::from_bits(i32::MIN)));
    let c_max = b.add_const(Val::fixed(Fixed::from_bits(i32::MAX)));
    let c_one = b.add_const(Val::fixed(Fixed::from_bits(1)));
    let f_wrap = b.add_function(
        "wrap_fixed",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushConst, 0, c_max),
            Inst::new(Op::PushConst, 0, c_one),
            Inst::op(Op::FixedAdd),
            Inst::op(Op::Pop),
            Inst::new(Op::PushConst, 0, c_min),
            Inst::op(Op::Neg),
            Inst::op(Op::ReturnVal),
        ],
    );

    let mut app = App::headless(120, 80);
    let mod_id = app
        .load_module(&load_mrvm_mod(b.encode()))
        .expect("load fixed test")
        .id();
    let out = VmRuntime::call(&mut app.world, mod_id, FnId(f_wrap), &[]).expect("wrapping Fixed");
    assert_eq!(out, Val::fixed(Fixed::from_bits(i32::MIN)));

    // 2. Host compose bridge that re-enters `VmRuntime::mount` hits `VmError::Reentrancy`
    let target_slot: Rc<Cell<Option<mirvm::ModuleId>>> = Rc::new(Cell::new(None));
    struct RecursiveBridge(Rc<Cell<Option<mirvm::ModuleId>>>);
    impl HostComposeBridge for RecursiveBridge {
        fn name(&self) -> &'static str {
            "recurse_back"
        }
        fn mount(
            &self,
            world: &mut World,
            parent: Entity,
            _args: &[Val],
        ) -> Result<Entity, VmError> {
            let target_mod = self.0.get().ok_or(VmError::ModuleNotFound)?;
            VmRuntime::mount(world, parent, target_mod, "entry", &[])?;
            Ok(parent)
        }
    }

    let mut rb = ModuleBuilder::new();
    rb.set_module_name("rec_mod");
    rb.set_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_READ));
    let imp = rb.add_import(ImportKind::HostCompose, "host", "recurse_back", 0);
    let bp = rb.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::MountHostCompose {
            import_idx: imp,
            arg_count: 0,
            arg_fns: [0; 4],
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let entry_fn = rb.add_function(
        "entry",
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
    rb.add_export(ExportKind::Compose, "entry", entry_fn, 0);

    let root = app.spawn_root().id();
    VmRuntime::ensure_installed(&mut app.world);
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .registry
        .register_host_compose(RecursiveBridge(Rc::clone(&target_slot)));
    let rec_id = app
        .load_module(&load_mrvm_mod(rb.encode()))
        .expect("load rec_mod")
        .id();
    target_slot.set(Some(rec_id));
    assert_eq!(
        VmRuntime::mount(&mut app.world, root, rec_id, "entry", &[]).unwrap_err(),
        VmError::Reentrancy
    );

    // 3. Self-recursive cross-module compose mount hits `CallDepthExceeded` / `OutOfFuel`
    let mut sm = ModuleBuilder::new();
    sm.set_module_name("self_rec");
    sm.set_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_READ));
    let self_imp = sm.add_import(ImportKind::ModuleCompose, "self_rec", "loop_ui", 0);
    let self_bp = sm.add_blueprint(vec![
        BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        },
        BlueprintOp::MountHostCompose {
            import_idx: self_imp,
            arg_count: 0,
            arg_fns: [0; 4],
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let self_fn = sm.add_function(
        "loop_ui",
        FunctionFlags::COMPOSE,
        1,
        1,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, self_bp),
            Inst::op(Op::ReturnVal),
        ],
    );
    sm.add_export(ExportKind::Compose, "loop_ui", self_fn, 0);
    let self_id = app
        .load_module(&load_mrvm_mod(sm.encode()))
        .expect("load self_rec")
        .id();
    let err = VmRuntime::mount(&mut app.world, root, self_id, "loop_ui", &[]).unwrap_err();
    assert!(
        matches!(err, VmError::CallDepthExceeded | VmError::OutOfFuel),
        "expected CallDepthExceeded or OutOfFuel, got {err:?}"
    );
}

#[test]
fn atomic_reload_rollback_preserves_ui_state_and_cleans_up_app_listeners() {
    let build_v = |compose_name: &str, label: &str, with_lifecycle: bool| -> Vec<u8> {
        let mut b = ModuleBuilder::new();
        b.set_module_name("atomic_pkg");
        b.set_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::MODELS));
        let init_s = b.add_str("init");
        b.add_model(
            "State",
            true,
            &[
                ("note", 1, Val::const_str(init_s)),
                ("opt_v", 0, Val::i32(7)),
                ("ticks", 0, Val::i32(0)),
            ],
        );
        let hi_str = b.add_str("live_note");
        let c_hi = b.add_const(Val::const_str(hi_str));
        let _set_note = b.add_function(
            "State::set_note",
            FunctionFlags::NONE,
            0,
            0,
            4,
            vec![
                Inst::new(Op::PushConst, 0, c_hi),
                Inst::op(Op::StrNew),
                Inst::new(Op::ModelStoreField, 0, 0),
                Inst::new(Op::ModelCommit, 0, 0),
                Inst::op(Op::Return),
            ],
        );
        b.add_export(ExportKind::Model, "State", 0, 0);

        let on_life = b.add_function(
            "on_life",
            FunctionFlags::NONE,
            0,
            0,
            4,
            vec![
                Inst::new(Op::ModelLoadFieldUntracked, 0, 2),
                Inst::new(Op::PushSmallI32, 0, 1),
                Inst::op(Op::Add),
                Inst::new(Op::ModelStoreField, 0, 2),
                Inst::new(Op::ModelCommit, 0, 0),
                Inst::op(Op::Return),
            ],
        );

        let lbl_s = b.add_str(label);
        let id_s = b.add_str("lbl");
        let mut ops = vec![
            BlueprintOp::SpawnWidget {
                widget_id: WidgetId::Text as u16,
            },
            BlueprintOp::SetNamedId { str_idx: id_s },
            BlueprintOp::SetStaticText {
                str_idx: lbl_s,
                capacity: 16,
            },
        ];
        if with_lifecycle {
            ops.push(BlueprintOp::BindEvent {
                event_id: EventId::Resumed as u16,
                captures: None,
                fn_idx: on_life,
            });
        }
        ops.push(BlueprintOp::PopWidget);
        ops.push(BlueprintOp::End);
        let bp = b.add_blueprint(ops);
        let comp_fn = b.add_function(
            compose_name,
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
        b.add_export(ExportKind::Compose, compose_name, comp_fn, 0);
        b.encode()
    };

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(build_v("view", "V1_OK", true)))
        .expect("load v1")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "view", &[]).expect("mount v1");
    app.step();

    // Mutate StringSlot (`note`) via fn 0 (`State::set_note`)
    VmRuntime::call(&mut app.world, mod_id, FnId(0), &[]).expect("set_note");
    let slot = app.module_model_slot(mod_id, "State").expect("State");
    assert!(
        app.read_model_field(slot, "note")
            .unwrap()
            .as_string_slot()
            .is_ok()
    );

    // Fire Suspend -> Resume lifecycle transition -> increments ticks to 1
    app.suspend();
    app.resume();
    app.step();
    assert_eq!(app.read_model_field(slot, "ticks"), Ok(Val::i32(1)));

    // Failed reload (new module removed exported compose `view`) -> MUST roll back atomically!
    let err = app
        .reload_module(
            mod_id,
            &load_mrvm_mod(build_v("renamed_view", "BROKEN", true)),
        )
        .unwrap_err();
    assert_eq!(err, VmError::FunctionNotFound);
    let lbl = app.world.resource::<IdMap>().unwrap().get("lbl").unwrap();
    assert_eq!(
        app.world.get::<Text>(lbl).unwrap().resolve(None).as_ref(),
        "V1_OK"
    );

    // Valid reload to V2 (without lifecycle listener):
    // 1. Live StringSlot + i32 fields survive!
    // 2. Old Resumed listener is cleaned up so future events no longer fire!
    app.reload_module(mod_id, &load_mrvm_mod(build_v("view", "V2_OK", false)))
        .expect("reload v2");
    app.step();
    let lbl = app.world.resource::<IdMap>().unwrap().get("lbl").unwrap();
    assert_eq!(
        app.world.get::<Text>(lbl).unwrap().resolve(None).as_ref(),
        "V2_OK"
    );
    assert!(
        app.read_model_field(slot, "note")
            .unwrap()
            .as_string_slot()
            .is_ok(),
        "StringSlot value must be preserved across hot reload"
    );
    assert_eq!(app.read_model_field(slot, "opt_v"), Ok(Val::i32(7)));

    app.suspend();
    app.resume();
    app.step();
    assert_eq!(
        app.read_model_field(slot, "ticks"),
        Ok(Val::i32(1)),
        "old Resumed listener must be unregistered on reload"
    );
}

#[test]
fn non_panicking_mount_renders_fault_frame_try_mount_errors_and_async_order_preserved() {
    let mut app = App::headless(280, 140);
    let root = app.spawn_root().id();

    // 1. `try_mount` returns Err on missing module (never panics)
    let res = app.compose(root, try_mount("missing_pkg::panel"));
    assert_eq!(res, Err(VmError::ModuleNotFound));

    // 2. `mount` NEVER panics on missing module — renders sci-fi `[MRVM // MOUNT FAULT]` frame!
    let fault_entity = app.compose(root, mount("missing_pkg::panel"));
    app.step();
    let texts = collect_all_texts(&app.world, fault_entity);
    assert!(
        texts.iter().any(|t| t.contains("MOUNT FAULT")),
        "expected sci-fi fault header in {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("missing_pkg::panel")),
        "expected failing target name in {texts:?}"
    );

    // 3. Multiple async deferred mounts resolve in exact child order via dedicated placeholders!
    let build_label_mod = |name: &str, text: &str| -> Vec<u8> {
        let mut b = ModuleBuilder::new();
        b.set_module_name(name);
        b.set_capabilities(CapabilityMask::UI_TREE);
        let s = b.add_str(text);
        let bp = b.add_blueprint(vec![
            BlueprintOp::SpawnWidget {
                widget_id: WidgetId::Text as u16,
            },
            BlueprintOp::SetStaticText {
                str_idx: s,
                capacity: 16,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        let f = b.add_function(
            "view",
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
        b.add_export(ExportKind::Compose, "view", f, 0);
        pack_mirx(b.encode())
    };

    struct DeferredModuleLoader {
        bytes_a: Rc<[u8]>,
        bytes_b: Rc<[u8]>,
        ready_a: Rc<Cell<bool>>,
        ready_b: Rc<Cell<bool>>,
    }
    impl Loader<Module> for DeferredModuleLoader {
        type State = ();

        fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
            match input {
                LoadInput::Token("async_a" | "async_b") => FormatMatch::Match,
                _ => FormatMatch::NoMatch,
            }
        }

        fn poll_load(
            &self,
            _: &mut (),
            cx: &mut LoadContext<'_>,
        ) -> Poll<Result<Module, LoadError>> {
            match cx.token() {
                "async_a" if self.ready_a.get() => Poll::Ready(
                    Module::from_mirx(Rc::clone(&self.bytes_a))
                        .map_err(|_| LoadError::Failed("invalid a")),
                ),
                "async_b" if self.ready_b.get() => Poll::Ready(
                    Module::from_mirx(Rc::clone(&self.bytes_b))
                        .map_err(|_| LoadError::Failed("invalid b")),
                ),
                "async_a" | "async_b" => {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
                _ => Poll::Ready(Err(LoadError::NotMine)),
            }
        }
    }

    let bytes_a = Rc::<[u8]>::from(build_label_mod("async_a", "FIRST"));
    let bytes_b = Rc::<[u8]>::from(build_label_mod("async_b", "SECOND"));
    let ready_a = Rc::new(Cell::new(false));
    let ready_b = Rc::new(Cell::new(false));

    let loader = DeferredModuleLoader {
        bytes_a,
        bytes_b,
        ready_a: Rc::clone(&ready_a),
        ready_b: Rc::clone(&ready_b),
    };

    let mut async_app = App::headless(240, 120);
    async_app.add_plugin(ModuleResourcesPlugin::new().with_loader(move |mgr| {
        mgr.add_loader(loader);
    }));
    let async_root = async_app.spawn_root().id();

    let slot_a = async_app.compose(async_root, mount("async_a::view"));
    let slot_b = async_app.compose(async_root, mount("async_b::view"));
    assert_ne!(
        slot_a, slot_b,
        "each pending async mount gets its own placeholder entity"
    );

    // Resolve out-of-order: B finishes first, then A!
    ready_b.set(true);
    async_app.step();
    ready_a.set(true);
    async_app.step();

    // Exact sibling order on async_root must remain [FIRST, SECOND]!
    assert_eq!(
        collect_all_texts(&async_app.world, async_root),
        vec!["FIRST", "SECOND"]
    );
}

#[test]
fn zero_copy_static_mirx_module_borrows_original_slice_directly() {
    let mut b = ModuleBuilder::new();
    b.set_module_name("rom_mod");
    b.add_function(
        "noop",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::op(Op::Return)],
    );
    let raw: &'static [u8] = Box::leak(pack_mirx(b.encode()).into_boxed_slice());

    let module = Module::from_mirx(ModuleBytes::Static(raw)).expect("zero-copy static load");
    let raw_start = raw.as_ptr() as usize;
    let raw_end = raw_start + raw.len();
    let mrvm_ptr = module.raw_bytes().as_ptr() as usize;
    assert!(
        mrvm_ptr >= raw_start && mrvm_ptr < raw_end,
        "Module::raw_bytes() must borrow directly inside the original static MIRX buffer"
    );
}

#[test]
fn verifier_rejects_invalid_transition_descriptors_and_scope_paths() {
    use mirui_schema::anim::AnimSlot;
    use mirui_schema::ease::EaseId;

    for (slot, kind, param_raw) in [
        (u8::MAX, EaseId::Linear as u8, 0),
        (AnimSlot::BgColor as u8, 127, 0),
        (AnimSlot::BgColor as u8, EaseId::Linear as u8, 1),
    ] {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        builder.add_blueprint(vec![
            BlueprintOp::SpawnWidget {
                widget_id: WidgetId::View as u16,
            },
            BlueprintOp::SetAnimSlot {
                slot,
                kind_or_ease: kind,
                duration_ms: 100,
                param_raw,
                is_ui_layer: true,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        assert!(matches!(
            verify_module(&builder.encode(), &VerifyLimits::default()),
            Err(VerifyError::InvalidBlueprint)
        ));
    }
    for code in [
        vec![Inst::op(Op::PopAnimOverride), Inst::op(Op::Return)],
        vec![Inst::op(Op::PushAnimOverride), Inst::op(Op::Return)],
        vec![Inst::op(Op::PushAnimOverride); 9],
        vec![
            Inst::op(Op::PushTrue),
            Inst::new(Op::JumpIfTrue, 0, 3),
            Inst::op(Op::PushAnimOverride),
            Inst::op(Op::Return),
        ],
    ] {
        let mut builder = ModuleBuilder::new();
        builder.add_function("scope", FunctionFlags::NONE, 0, 0, 4, code);
        assert!(matches!(
            verify_module(&builder.encode(), &VerifyLimits::default()),
            Err(VerifyError::InvalidAnimationScope { .. })
        ));
    }
}

#[test]
fn verifier_checks_documents_and_text_editing_bindings() {
    use mirvm::format::{DocumentOpKind, ModelFieldSchema};

    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let flags = ModelFieldSchema::with_type_meta(0, false, ModelFieldSchema::DOCUMENT_TAG, 0);
    let document = |text: &str, capacity: u32| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
        let mut default = Val::const_str(builder.add_str(text));
        default.data = capacity;
        builder.add_model("Notes", false, &[("doc", flags, default)]);
        verify_module(&builder.encode(), &limits).map(|_| ())
    };
    assert_eq!(document("Draft", 12), Ok(()));
    for (text, capacity) in [("Draft", 2), ("", u32::MAX)] {
        assert!(matches!(
            document(text, capacity),
            Err(VerifyError::InvalidModelField { .. })
        ));
    }
    let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::MODELS);
    builder.add_model("Notes", false, &[("doc", flags, Val::UNIT)]);
    assert!(matches!(
        verify_module(&builder.encode(), &limits),
        Err(VerifyError::InvalidModelField { .. })
    ));

    for inst in [
        Inst::new(Op::DocumentOp, u8::MAX, 0),
        Inst::new(Op::DocumentOp, DocumentOpKind::Len as u8, 1),
    ] {
        let mut builder = ModuleBuilder::new();
        builder.add_function(
            "f",
            FunctionFlags::NONE,
            0,
            0,
            4,
            vec![Inst::op(Op::PushUnit), inst, Inst::op(Op::Return)],
        );
        assert!(matches!(
            verify_module(&builder.encode(), &limits),
            Err(VerifyError::InvalidOpcode { .. })
        ));
    }

    for fn_idx in [u16::MAX, 0, 1] {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        builder.add_function(
            "takes_argument",
            FunctionFlags::NONE,
            1,
            1,
            1,
            vec![Inst::op(Op::Return)],
        );
        builder.add_blueprint(vec![
            BlueprintOp::SpawnWidget {
                widget_id: WidgetId::View as u16,
            },
            BlueprintOp::BindTextEditing { fn_idx },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        let result = verify_module(&builder.encode(), &limits).map(|_| ());
        if fn_idx == u16::MAX {
            assert!(result.is_ok());
        } else {
            assert!(matches!(result, Err(VerifyError::InvalidBlueprint)));
        }
    }
}

#[test]
fn verifier_checks_native_widget_ops() {
    use mirui_schema::prop::PropertyEffectRole;

    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    // Function 0: fn(parent) -> Entity; 1: fn(widget); 2: fn(widget, mode).
    let verify = |ops: Vec<BlueprintOp>| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        let ret = vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::ReturnVal)];
        builder.add_function("spawn", FunctionFlags::NONE, 1, 1, 2, ret);
        let slots = |param_slots| mirvm::format::FunctionSlots {
            param_slots,
            ret_slots: 0,
            local_slots: param_slots,
            max_stack: 1,
        };
        let done = || vec![Inst::op(Op::Return)];
        builder.add_function_slots("set", FunctionFlags::NONE, slots(1), done());
        builder.add_function_slots("bind", FunctionFlags::NONE, slots(2), done());
        builder.add_blueprint(ops);
        verify_module(&builder.encode(), &limits).map(|_| ())
    };
    let tree = |spawn: u16, set: u16, bind: u16| {
        vec![
            BlueprintOp::SpawnNative { fn_idx: spawn },
            BlueprintOp::SetNativeProp { fn_idx: set },
            BlueprintOp::BindNativeProp {
                fn_idx: bind,
                role: PropertyEffectRole::Display,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]
    };
    assert_eq!(verify(tree(0, 1, 2)), Ok(()));
    for (spawn, set, bind) in [(1, 1, 2), (0, 0, 2), (0, 1, 1), (0, 1, 9)] {
        assert!(matches!(
            verify(tree(spawn, set, bind)),
            Err(VerifyError::InvalidBlueprint)
        ));
    }
    // Props need a widget to apply to.
    for op in [
        BlueprintOp::SetNativeProp { fn_idx: 1 },
        BlueprintOp::BindNativeProp {
            fn_idx: 2,
            role: PropertyEffectRole::Ordinary,
        },
    ] {
        assert!(matches!(
            verify(vec![op, BlueprintOp::End]),
            Err(VerifyError::InvalidBlueprint)
        ));
    }
}

/// A stateful bind's function takes the widget, the mode and its state and
/// returns the state; the state is 1 to 4 slots, on a widget.
#[test]
fn verifier_checks_stateful_binds() {
    use mirui_schema::prop::PropertyEffectRole;

    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    // Function 0: fn(parent) -> Entity; 1: fn(widget, mode, a, b) -> (a, b);
    // 2: fn(widget, mode).
    let verify = |ops: Vec<BlueprintOp>| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        let ret = vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::ReturnVal)];
        builder.add_function("spawn", FunctionFlags::NONE, 1, 1, 2, ret);
        let kept = mirvm::format::FunctionSlots {
            param_slots: 4,
            ret_slots: 2,
            local_slots: 4,
            max_stack: 2,
        };
        let back = vec![
            Inst::new(Op::LoadLocal, 0, 2),
            Inst::new(Op::LoadLocal, 0, 3),
            Inst::op(Op::Ret),
        ];
        builder.add_function_slots("style", FunctionFlags::NONE, kept, back);
        let plain = mirvm::format::FunctionSlots {
            param_slots: 2,
            ret_slots: 0,
            local_slots: 2,
            max_stack: 1,
        };
        builder.add_function_slots(
            "bind",
            FunctionFlags::NONE,
            plain,
            vec![Inst::op(Op::Return)],
        );
        builder.add_blueprint(ops);
        verify_module(&builder.encode(), &limits).map(|_| ())
    };
    let tree = |fn_idx: u16, state_slots: u8| {
        vec![
            BlueprintOp::SpawnNative { fn_idx: 0 },
            BlueprintOp::BindStatefulProp {
                fn_idx,
                role: PropertyEffectRole::Display,
                state_slots,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]
    };
    assert_eq!(verify(tree(1, 2)), Ok(()));
    for (fn_idx, state_slots) in [(1, 1), (1, 0), (1, 5), (2, 2), (0, 2), (9, 2)] {
        assert!(
            matches!(
                verify(tree(fn_idx, state_slots)),
                Err(VerifyError::InvalidBlueprint)
            ),
            "{fn_idx} {state_slots}"
        );
    }
    let bare = BlueprintOp::BindStatefulProp {
        fn_idx: 1,
        role: PropertyEffectRole::Display,
        state_slots: 2,
    };
    assert!(matches!(
        verify(vec![bare, BlueprintOp::End]),
        Err(VerifyError::InvalidBlueprint)
    ));
}

#[test]
fn verifier_checks_branch_ops() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    // Function 0: fn() -> i32; 1: fn(widget). Blueprint 0 holds the op and
    // blueprints 1 and 2 are the bodies.
    let verify = |op: BlueprintOp| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        let select = vec![Inst::new(Op::PushSmallI32, 0, 0), Inst::op(Op::ReturnVal)];
        builder.add_function("select", FunctionFlags::NONE, 0, 0, 1, select);
        let set = mirvm::format::FunctionSlots {
            param_slots: 1,
            ret_slots: 0,
            local_slots: 1,
            max_stack: 1,
        };
        builder.add_function_slots("set", FunctionFlags::NONE, set, vec![Inst::op(Op::Return)]);
        builder.add_blueprint(vec![op, BlueprintOp::End]);
        builder.add_blueprint(vec![BlueprintOp::End]);
        builder.add_blueprint(vec![BlueprintOp::End]);
        verify_module(&builder.encode(), &limits).map(|_| ())
    };
    let ops = |select_fn: u16, first_bp: u16, count: u8| {
        [
            BlueprintOp::MountBranch {
                select_fn,
                first_bp,
                count,
            },
            BlueprintOp::BindBranches {
                select_fn,
                first_bp,
                count,
            },
            BlueprintOp::RebuildBranch {
                select_fn,
                first_bp,
                count,
            },
        ]
    };
    for op in ops(0, 1, 2) {
        assert_eq!(verify(op), Ok(()));
    }
    // A selector with a parameter; an empty range, one past the last
    // blueprint, and one holding the op's own blueprint.
    for (select_fn, first_bp, count) in [(1, 1, 2), (0, 1, 0), (0, 2, 2), (0, 0, 1)] {
        for op in ops(select_fn, first_bp, count) {
            assert!(verify(op).is_err(), "{select_fn} {first_bp} {count}");
        }
    }
}

#[test]
fn verifier_checks_mount_walk() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    // Function 0: fn() -> i32. Blueprint 0 holds the op under a widget and
    // blueprint 1 is the row.
    let verify = |count_fn_idx: u16, item_bp_idx: u16, var_arg_idx: u8| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        let count = vec![Inst::new(Op::PushSmallI32, 2, 0), Inst::op(Op::ReturnVal)];
        builder.add_function("count", FunctionFlags::NONE, 0, 0, 1, count);
        builder.add_blueprint(vec![
            BlueprintOp::SpawnWidget { widget_id: 0 },
            BlueprintOp::MountWalk {
                count_fn_idx,
                item_bp_idx,
                var_arg_idx,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        builder.add_blueprint(vec![BlueprintOp::End]);
        let bytes = builder.encode();
        verify_module(&bytes, &limits).map(|_| {
            let module = mirvm::Module::from_mrvm(bytes.clone()).unwrap();
            let view = module.view().unwrap();
            view.blueprint_stream(0)
                .unwrap()
                .map(|op| op.unwrap())
                .collect::<Vec<_>>()
        })
    };
    let ops = verify(0, 1, 7).unwrap();
    assert_eq!(
        ops[1],
        BlueprintOp::MountWalk {
            count_fn_idx: 0,
            item_bp_idx: 1,
            var_arg_idx: 7,
        }
    );
    // An argument past the eighth, a missing function or row, and the
    // op's own blueprint as its row.
    for (count_fn, item_bp, var_arg) in [(0, 1, 8), (1, 1, 0), (0, 2, 0), (0, 0, 0)] {
        assert!(
            verify(count_fn, item_bp, var_arg).is_err(),
            "{count_fn} {item_bp} {var_arg}"
        );
    }
}

#[test]
fn walks_verify_at_the_root_of_a_blueprint() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    // A row or an arm mounted in place may start with a walk, as it may
    // start with a branch: no widget of its own around it.
    for walk in [
        BlueprintOp::MountWalk {
            count_fn_idx: 0,
            item_bp_idx: 1,
            var_arg_idx: 0,
        },
        BlueprintOp::BindReactiveWalk {
            count_fn_idx: 0,
            item_bp_idx: 1,
            var_arg_idx: 0,
        },
    ] {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        let count = vec![Inst::new(Op::PushSmallI32, 2, 0), Inst::op(Op::ReturnVal)];
        builder.add_function("count", FunctionFlags::NONE, 0, 0, 1, count);
        builder.add_blueprint(vec![walk, BlueprintOp::End]);
        builder.add_blueprint(vec![BlueprintOp::End]);
        assert_eq!(
            verify_module(&builder.encode(), &limits).map(|_| ()),
            Ok(())
        );
    }
}

/// A typed `@` value: it round-trips with its dependencies, and the
/// verifier refuses a missing function, a bad axis and the op outside a
/// widget.
#[test]
fn verifier_checks_native_layout_props() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let verify = |fn_idx: u16, dep_count: u8, axis: u8, in_widget: bool| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::UI_TREE);
        let apply = vec![Inst::new(Op::PushSmallI32, 0, 0), Inst::op(Op::ReturnVal)];
        builder.add_function("apply", FunctionFlags::NONE, 1, 1, 1, apply);
        let named = builder.add_str("panel");
        let op = BlueprintOp::BindNativeLayoutProp {
            fn_idx,
            dep_count,
            dep_axes: [axis, 1, 0, 0],
            dep_named_strs: [named, u16::MAX, u16::MAX, u16::MAX],
        };
        builder.add_blueprint(if in_widget {
            vec![
                BlueprintOp::SpawnWidget { widget_id: 0 },
                op,
                BlueprintOp::PopWidget,
                BlueprintOp::End,
            ]
        } else {
            vec![op, BlueprintOp::End]
        });
        let bytes = builder.encode();
        verify_module(&bytes, &limits).map(|_| {
            let module = mirvm::Module::from_mrvm(bytes.clone()).unwrap();
            let view = module.view().unwrap();
            view.blueprint_stream(0)
                .unwrap()
                .map(|op| op.unwrap())
                .collect::<Vec<_>>()
        })
    };
    let ops = verify(0, 2, 0, true).unwrap();
    assert!(matches!(
        ops[1],
        BlueprintOp::BindNativeLayoutProp {
            fn_idx: 0,
            dep_count: 2,
            dep_axes: [0, 1, _, _],
            dep_named_strs: [_, u16::MAX, _, _],
        }
    ));
    for (fn_idx, dep_count, axis, in_widget) in [(1, 1, 0, true), (0, 1, 2, true), (0, 1, 0, false)]
    {
        assert!(
            verify(fn_idx, dep_count, axis, in_widget).is_err(),
            "{fn_idx} {dep_count} {axis} {in_widget}"
        );
    }
}
