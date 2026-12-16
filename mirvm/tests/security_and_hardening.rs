#![cfg(feature = "std")]

use std::cell::Cell;
use std::rc::Rc;
use std::task::Poll;

use mirui::api::{CallableRef, NativeApi};
use mirui::app::App;
use mirui::core::resource::{FormatMatch, LoadContext, LoadError, LoadInput, Loader};
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::Children;
use mirui::ui::widgets::Text;
use mirui_schema::prop::PropId;
use mirvm::error::{TrapCode, VerifyError, VmError};
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, Inst, ModelSchema, ModuleBuilder,
    ModuleEventSchema, Op, VerifyLimits, verify_module,
};
use mirvm::num::{ArithOp, NumKind, UnaryOp};
use mirvm::runtime::{FnId, MirvmAppExt, VmRuntime};
use mirvm::val::{HandleKind, Val};
use mirvm::{Module, ModulePackage, ModuleResourcesPlugin, mount, try_mount};

fn dummy_spawn_fn(b: &mut ModuleBuilder) -> u16 {
    b.add_function(
        "spawn",
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::ReturnVal)],
    )
}

fn mirui_spawn_fn(b: &mut ModuleBuilder, widget_name: &str) -> u16 {
    let desc = mirui::api::Mirui::description();
    let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    let callable_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == widget_name => Some(id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing WidgetSpawn for {widget_name}"));
    let imp = b.add_native_import(dep, callable_id, 1, 1);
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
    b.add_const(Val::handle(HandleKind::StringSlot, 42));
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

    // 2. Unbalanced SpawnNative without PopWidget -> InvalidBlueprint
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::UI_TREE);
    let spawn = dummy_spawn_fn(&mut b);
    b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn },
        BlueprintOp::End,
    ]);
    assert_eq!(
        verify_module(&b.encode(), &limits).unwrap_err(),
        VerifyError::InvalidBlueprint
    );

    // 3. Self-referential BindReactiveWalk cycle -> BlueprintCycle
    let mut b = ModuleBuilder::new();
    b.set_capabilities(CapabilityMask::UI_TREE);
    let spawn = dummy_spawn_fn(&mut b);
    let count_fn = b.add_function(
        "cnt",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![Inst::new(Op::PushSmallI32, 0, 1), Inst::op(Op::ReturnVal)],
    );
    b.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn },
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
        let spawn = dummy_spawn_fn(&mut b);
        let owner_fn = b.add_function(
            "owner",
            FunctionFlags::NONE,
            0,
            0,
            1,
            vec![Inst::new(Op::PushSmallI32, 0, 0), Inst::op(Op::ReturnVal)],
        );
        b.add_blueprint(vec![
            BlueprintOp::SpawnNative { fn_idx: spawn },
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

    // 4. Static stack underflow caught by CFG verifier -> StackUnderflow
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
    // Module A creates a string slot and returns its handle.
    let mut ba = ModuleBuilder::new();
    ba.set_module_name("mod_a");
    let sidx = ba.add_str("secret_a");
    let c_str = ba.add_const(Val::const_str(sidx));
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

    // Module B attempts to mutate A's string, despawn a host entity, and exceed string caps.
    let mut bb = ModuleBuilder::new();
    bb.set_module_name("mod_b");
    bb.set_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::ECS_SYSTEMS));
    let sb = bb.add_str("s");
    let c_sb = bb.add_const(Val::const_str(sb));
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
    let spam_str = bb.add_function(
        "spam_str",
        FunctionFlags::NONE,
        0,
        0,
        4,
        vec![
            Inst::new(Op::PushConst, 0, c_sb),
            Inst::op(Op::StrNew),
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
            Inst::op(Op::CmdDespawn),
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

    let str_a = VmRuntime::call(&mut app.world, mod_a, FnId(mk_str), &[]).expect("mk_str A");

    // Cross-module StrClear rejected!
    assert!(
        VmRuntime::call(&mut app.world, mod_b, FnId(steal_str), &[str_a]).is_err(),
        "cross-module StrClear must fail"
    );
    // Despawning a host-owned entity rejected!
    assert_eq!(
        VmRuntime::exec_ecs_fn(
            &mut app.world,
            mod_b,
            FnId(hijack_entity),
            &[Val::from_entity(host_root)],
            Default::default(),
        ),
        Err(VmError::PermissionDenied)
    );

    // Per-module string cap enforced (TrapCode::StringBudget after max_string_slots_per_module)
    let limit = VerifyLimits::default().max_string_slots_per_module as usize;
    for _ in 0..limit {
        VmRuntime::call(&mut app.world, mod_b, FnId(spam_str), &[]).expect("within cap");
    }
    assert!(matches!(
        VmRuntime::call(&mut app.world, mod_b, FnId(spam_str), &[]),
        Err(VmError::Trap(t)) if t.code == TrapCode::StringBudget
    ));
}

#[test]
fn runtime_fixed_arithmetic_wraps_without_panicking_and_nested_recursion_hits_depth_cap() {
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
            Inst::new(
                Op::Arith,
                (ArithOp::Add as u8) << 4 | NumKind::Fixed as u8,
                0,
            ),
            Inst::op(Op::Pop),
            Inst::new(Op::PushConst, 0, c_min),
            Inst::new(
                Op::Unary,
                (UnaryOp::Neg as u8) << 4 | NumKind::Fixed as u8,
                0,
            ),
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

    // 2. Self-recursive local compose is rejected statically as a blueprint cycle,
    // and self-recursive bytecode function calls hit `CallDepthExceeded`.
    let mut sm = ModuleBuilder::new();
    sm.set_module_name("self_rec");
    sm.set_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
    let spawn_col = mirui_spawn_fn(&mut sm, "Column");
    let loop_name = sm.add_str("loop_ui");
    let self_bp = sm.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_col },
        BlueprintOp::MountLocalCompose {
            name_idx: loop_name,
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
    assert!(matches!(
        verify_module(&sm.encode(), &VerifyLimits::default()),
        Err(VerifyError::BlueprintCycle { .. })
    ));

    let mut rf = ModuleBuilder::new();
    rf.set_module_name("rec_fn");
    let rec = rf.add_function(
        "recurse",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::new(Op::Call, 0, 0), Inst::op(Op::ReturnVal)],
    );
    let rec_id = app
        .load_module(&load_mrvm_mod(rf.encode()))
        .expect("load rec_fn")
        .id();
    let err = VmRuntime::call(&mut app.world, rec_id, FnId(rec), &[]).unwrap_err();
    assert_eq!(err, VmError::CallDepthExceeded);
}

#[test]
fn atomic_reload_rollback_preserves_ui_state_and_cleans_up_app_listeners() {
    let build_v = |compose_name: &str, label: &str, with_lifecycle: bool| -> Vec<u8> {
        let mut b = ModuleBuilder::new();
        b.set_module_name("atomic_pkg");
        b.set_capabilities(
            CapabilityMask::UI_TREE
                .union(CapabilityMask::MODELS)
                .union(CapabilityMask::HOST_WRITE),
        );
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
                Inst::new(Op::Arith, (ArithOp::Add as u8) << 4 | NumKind::I32 as u8, 0),
                Inst::new(Op::ModelStoreField, 0, 2),
                Inst::new(Op::ModelCommit, 0, 0),
                Inst::op(Op::Return),
            ],
        );

        let spawn_text = mirui_spawn_fn(&mut b, "Text");
        let lbl_s = b.add_str(label);
        let c_lbl = b.add_const(Val::const_str(lbl_s));
        let mut ops = vec![
            BlueprintOp::SpawnNative { fn_idx: spawn_text },
            BlueprintOp::SetConstProp {
                prop_id: PropId::TextContent as u16,
                const_idx: c_lbl,
            },
        ];
        if with_lifecycle {
            let desc = mirui::api::Mirui::description();
            let dep = b.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
            let tap_bind_id = desc
                .callables()
                .find_map(|(id, c)| match c {
                    CallableRef::EventBind(e) if e.name == "Tap" => Some(id),
                    _ => None,
                })
                .expect("missing EventBind for Tap");
            let tap_imp = b.add_native_import(dep, tap_bind_id, 1, 0);
            ops.push(BlueprintOp::BindEvent {
                event_id: ModuleEventSchema::NATIVE_BIND_BASE + tap_imp,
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

    // Fire Tap on V1 entity -> increments ticks to 1
    let v1_lbl = app.world.get::<Children>(root).unwrap().0[0];
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &mirui::input::event::gesture::GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: v1_lbl,
        },
        1,
    )
    .unwrap();
    mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();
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
    let lbl = app.world.get::<Children>(root).unwrap().0[0];
    assert_eq!(
        app.world.get::<Text>(lbl).unwrap().resolve(None).as_ref(),
        "V1_OK"
    );

    // Valid reload to V2 (without tap listener):
    // 1. Live StringSlot + i32 fields survive!
    // 2. Old entity and listener are cleaned up so future events no longer fire!
    app.reload_module(mod_id, &load_mrvm_mod(build_v("view", "V2_OK", false)))
        .expect("reload v2");
    app.step();
    let lbl = app.world.get::<Children>(root).unwrap().0[0];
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

    for target in [v1_lbl, lbl] {
        let _ = mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &mirui::input::event::gesture::GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target,
            },
            2,
        );
    }
    let _ = mirui::__macro_support::flush_entity_events(&mut app.world);
    app.step();
    assert_eq!(
        app.read_model_field(slot, "ticks"),
        Ok(Val::i32(1)),
        "old Tap listener must be unregistered on reload"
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
        b.set_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
        let spawn_text = mirui_spawn_fn(&mut b, "Text");
        let s = b.add_str(text);
        let c_s = b.add_const(Val::const_str(s));
        let bp = b.add_blueprint(vec![
            BlueprintOp::SpawnNative { fn_idx: spawn_text },
            BlueprintOp::SetConstProp {
                prop_id: PropId::TextContent as u16,
                const_idx: c_s,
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

    let module = Module::from_mirx(raw).expect("zero-copy static load");
    let raw_start = raw.as_ptr() as usize;
    let raw_end = raw_start + raw.len();
    let mrvm_ptr = module.raw_bytes().as_ptr() as usize;
    assert!(
        mrvm_ptr >= raw_start && mrvm_ptr < raw_end,
        "Module::raw_bytes() must borrow directly inside the original static MIRX buffer"
    );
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
        let spawn = dummy_spawn_fn(&mut builder);
        builder.add_blueprint(vec![
            BlueprintOp::SpawnNative { fn_idx: spawn },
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
    for (count_fn, item_bp, var_arg) in [(0, 1, 8), (2, 1, 0), (0, 2, 0), (0, 0, 0)] {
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
        let spawn = dummy_spawn_fn(&mut builder);
        let named = builder.add_str("panel");
        let op = BlueprintOp::BindNativeLayoutProp {
            fn_idx,
            dep_count,
            dep_axes: [axis, 1, 0, 0],
            dep_named_strs: [named, u16::MAX, u16::MAX, u16::MAX],
        };
        builder.add_blueprint(if in_widget {
            vec![
                BlueprintOp::SpawnNative { fn_idx: spawn },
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
    for (fn_idx, dep_count, axis, in_widget) in [(2, 1, 0, true), (0, 1, 2, true), (0, 1, 0, false)]
    {
        assert!(
            verify(fn_idx, dep_count, axis, in_widget).is_err(),
            "{fn_idx} {dep_count} {axis} {in_widget}"
        );
    }
}

#[test]
fn failed_remount_restores_same_name_asset_and_releases_the_candidate() {
    use mirui::render::font::FontManager;
    use mirvm::BundleFont;
    use std::rc::{Rc, Weak};
    fn package(size: u16, trap: bool) -> (Module, Weak<[u8]>) {
        let mut b = ModuleBuilder::new()
            .with_module_name("layer")
            .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
        let text = mirui_spawn_fn(&mut b, "Text");
        let bp = b.add_blueprint(vec![
            BlueprintOp::SpawnNative { fn_idx: text },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        let body = if trap {
            vec![Inst::new(Op::Trap, 0, 12)]
        } else {
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::MountBlueprint, 0, bp),
                Inst::op(Op::ReturnVal),
            ]
        };
        let entry = b.add_function("view", FunctionFlags::COMPOSE, 1, 1, 4, body);
        b.add_export(ExportKind::Compose, "view", entry, 0);
        let font = include_bytes!("../../src/render/font/assets/default.mirx");
        let data: Rc<[u8]> = ModulePackage::new(b.encode())
            .with_font("menu", size, BundleFont::from_mirx(font).unwrap())
            .encode_mirx()
            .unwrap()
            .into();
        let weak = Rc::downgrade(&data);
        (Module::from_mirx(data).unwrap(), weak)
    }

    let mut app = App::headless(80, 80);
    let root = app.spawn_root().id();
    let (first, _) = package(10, false);
    let id = VmRuntime::instantiate_module(&mut app.world, &first).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "view", &[]).unwrap();
    let original = app.world.resource::<FontManager>().unwrap().resolve("menu");
    assert_eq!(original.size, 10);
    let (bad, weak) = package(18, true);
    assert!(VmRuntime::reload_module(&mut app.world, id, &bad).is_err());
    drop(bad);
    assert!(
        weak.upgrade().is_none(),
        "a failed replacement retained its binary"
    );
    assert!(original.ptr_eq(&app.world.resource::<FontManager>().unwrap().resolve("menu")));
    let (next, _) = package(12, false);
    VmRuntime::reload_module(&mut app.world, id, &next).unwrap();
    assert_eq!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resolve("menu")
            .size,
        12
    );
}
