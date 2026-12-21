use super::*;
use alloc::vec;

fn component_builder() -> ModuleBuilder {
    let mut builder = ModuleBuilder::new();
    let field = builder.add_str("speed");
    builder.add_component(
        "Speed",
        vec![ComponentFieldSchema {
            name_str_idx: field,
            ty_tag: ValTag::Fixed as u8,
            enum_hash: 0,
            default_val: Val::fixed(mirui::types::Fixed::ZERO),
        }],
    );
    builder
}

#[test]
fn plain_fields_hold_any_slot_and_are_never_optional() {
    let plain = |ty_tag| {
        let mut builder = ModuleBuilder::new();
        let names = [builder.add_str("0"), builder.add_str("1")];
        builder.add_component(
            "Pulse",
            names
                .iter()
                .map(|&name_str_idx| ComponentFieldSchema {
                    name_str_idx,
                    ty_tag,
                    enum_hash: 0,
                    default_val: Val::UNIT,
                })
                .collect(),
        );
        builder.encode()
    };
    let bytes = plain(PLAIN_COMPONENT_FIELD);
    let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
    let field = view.get_component(0).unwrap().get_field(1).unwrap();
    for val in [
        Val::i32(-3),
        Val::u32(7),
        Val::fixed(mirui::types::Fixed::ONE),
        Val::NONE,
    ] {
        assert!(field.accepts(val), "{val:?}");
    }
    assert!(!field.accepts(Val::scratch_str(0, 0)));
    assert!(matches!(
        verify_module(
            &plain(PLAIN_COMPONENT_FIELD | OPTIONAL_COMPONENT_FIELD),
            &VerifyLimits::default()
        ),
        Err(VerifyError::InvalidComponentSchema)
    ));
}

fn scheduled_builder() -> ModuleBuilder {
    let mut builder = component_builder();
    let fn_idx = builder.add_function(
        "update",
        FunctionFlags::NONE,
        0,
        0,
        1,
        vec![Inst::op(Op::PushUnit), Inst::op(Op::Return)],
    );
    builder.add_system(
        "update",
        SystemDesc {
            fn_idx,
            slot: 3,
            exported: true,
            required_local_count: 1,
            ..SystemDesc::default()
        },
        0,
    );
    builder.add_system(
        "timer",
        SystemDesc {
            fn_idx,
            slot: TIMER_MODE_REPEAT,
            exported: true,
            timer: true,
            timer_period_ms: 32,
            timer_aux: u32::MAX,
            ..SystemDesc::default()
        },
        0,
    );
    builder
}

#[test]
fn pack_keeps_components_and_systems() {
    let original = scheduled_builder().encode();
    let before = verify_module(&original, &VerifyLimits::default()).unwrap();
    let unchecked = verify_module_unchecked_slice(&original);
    assert_eq!(unchecked.components, before.components);
    assert_eq!(unchecked.systems, before.systems);
    let packed = crate::ModulePackage::new(original.as_slice())
        .with_i18n(mirui::core::i18n::Locale::EnUs, "test", "Asset")
        .encode_mirx()
        .unwrap();
    let packaged = crate::Module::from_mirx(packed).unwrap();
    let after = packaged.view().unwrap();
    assert_eq!(after.bundle_asset_count(), 1);
    assert_eq!(before.components, after.components);
    assert_eq!(before.systems, after.systems);
    assert_eq!(after.system_count(), 2);
    assert_eq!(
        after.get_system(0).unwrap().system_slot(),
        Some(mirui::ecs::SystemSlot::Animation)
    );
    assert_eq!(after.get_system(1).unwrap().timer_aux, u32::MAX);
    assert_eq!(after.get_export(1).unwrap().kind, ExportKind::Timer);
}

#[test]
fn pack_preserves_verified_installers_and_rejects_bad_registration_operands() {
    let build = |operation| {
        let mut builder = scheduled_builder();
        let function = builder.add_function(
            "setup",
            FunctionFlags::NONE,
            0,
            0,
            1,
            vec![operation, Inst::op(Op::Return)],
        );
        builder.add_system(
            "setup",
            SystemDesc {
                fn_idx: function,
                exported: true,
                install: true,
                ..SystemDesc::default()
            },
            0,
        );
        builder.encode()
    };
    let bytes = build(Inst::new(Op::SetupAddSystem, 0, 0));
    let packed = crate::ModulePackage::new(bytes.as_slice())
        .with_i18n(mirui::core::i18n::Locale::EnUs, "test", "Asset")
        .encode_mirx()
        .unwrap();
    let module = crate::Module::from_mirx(packed).unwrap();
    let view = module.view().unwrap();
    assert_eq!(view.get_export(2).unwrap().kind, ExportKind::Install);
    assert!(view.get_system(2).unwrap().install);
    assert_eq!(module.meta().installs, ["setup"]);
    assert_eq!(module.meta().system_count, 1);

    for operation in [
        Inst::new(Op::SetupAddTimer, 0, 0),
        Inst::new(Op::SetupAddSystem, 1, 0),
        Inst::new(Op::SetupAddSystem, 0, 2),
    ] {
        let bytes = build(operation);
        assert!(matches!(
            verify_module(&bytes, &VerifyLimits::default()),
            Err(VerifyError::InvalidOpcode { .. })
        ));
    }
}

#[test]
fn verifier_rejects_invalid_scheduled_metadata_and_truncation() {
    let limits = VerifyLimits::default();
    for mutate in [
        |desc: &mut SystemDesc| desc.fn_idx = u16::MAX,
        |desc: &mut SystemDesc| desc.slot = u8::MAX,
        |desc: &mut SystemDesc| desc.init_param_count = 5,
        |desc: &mut SystemDesc| desc.required_locals[0] = 1,
        |desc: &mut SystemDesc| {
            desc.required_builtin_count = 1;
            desc.required_builtins[0] = u8::MAX;
        },
        |desc: &mut SystemDesc| desc.name_str_idx = u16::MAX,
    ] {
        let mut builder = scheduled_builder();
        mutate(&mut builder.systems[0]);
        assert!(matches!(
            verify_module(&builder.encode(), &limits),
            Err(VerifyError::InvalidSystem { index: 0 })
        ));
    }
    // A system or timer takes no value parameter, even one its function accepts.
    for timer in [false, true] {
        let mut builder = scheduled_builder();
        let takes_value = builder.add_function(
            "takes_value",
            FunctionFlags::NONE,
            1,
            1,
            1,
            vec![Inst::op(Op::PushUnit), Inst::op(Op::Return)],
        );
        let desc = &mut builder.systems[usize::from(timer)];
        desc.fn_idx = takes_value;
        desc.init_param_count = 1;
        desc.init_param_types[0] = crate::val::ValTag::I32 as u8;
        assert!(matches!(
            verify_module(&builder.encode(), &limits),
            Err(VerifyError::InvalidSystem { index }) if index == u16::from(timer)
        ));
    }

    let mut builder = scheduled_builder();
    builder.exports[0].name_str_idx = builder.add_str("wrong");
    assert!(matches!(
        verify_module(&builder.encode(), &limits),
        Err(VerifyError::InvalidExport { index: 0 })
    ));

    let original = scheduled_builder().encode();
    let directory = MRVM_HEADER_LEN + 11 * SECTION_ENTRY_LEN;
    for len in 1..(2 + 2 * SystemDesc::LEN) {
        let mut bytes = original.clone();
        bytes[directory + 8..directory + 12].copy_from_slice(&(len as u32).to_le_bytes());
        let payload_end = bytes.len() - 4;
        let checksum = crc32_ieee(&bytes[..payload_end]);
        bytes[payload_end..].copy_from_slice(&checksum.to_le_bytes());
        assert!(
            matches!(verify_module(&bytes, &limits), Err(VerifyError::Truncated)),
            "descriptor prefix {len}"
        );
    }
}

#[test]
fn required_components_preserve_fields_and_validate_targets_and_initializers() {
    let build = |targets: &[u16], init: u16| {
        let mut builder = component_builder();
        builder.add_component("Marker", vec![]);
        for &target in targets {
            builder.add_component_requirement(
                0,
                ComponentRequirement {
                    target,
                    init_fn_idx: init,
                },
            );
        }
        for params in [1, 0] {
            builder.add_function_slots(
                "init",
                FunctionFlags::NONE,
                FunctionSlots {
                    param_slots: params,
                    ret_slots: 0,
                    local_slots: params,
                    max_stack: 0,
                },
                vec![Inst::op(Op::Ret)],
            );
        }
        builder.encode()
    };
    let bytes = build(&[1], 0);
    let limits = VerifyLimits::default();
    let view = verify_module(&bytes, &limits).unwrap();
    let first = view.get_component(0).unwrap();
    assert_eq!(
        first.get_field(0).unwrap().default_val,
        Val::fixed(mirui::types::Fixed::ZERO)
    );
    assert!(first.get_field(1).is_none());
    assert_eq!(
        first.requirements().next(),
        Some(ComponentRequirement {
            target: 1,
            init_fn_idx: 0
        })
    );
    assert_eq!(view.get_component(1).unwrap().requirements().count(), 0);

    for (targets, init) in [
        (&[0][..], 0),
        (&[2], 0),
        (&[1, 1], 0),
        (&[1], 1),
        (&[1], 2),
        (&[mirui_schema::ecs::NATIVE_COMP_BIT], 0),
    ] {
        assert_eq!(
            verify_module(&build(targets, init), &limits).unwrap_err(),
            VerifyError::InvalidComponentSchema
        );
    }
}

#[test]
fn verifier_checks_component_count_size_and_defaults() {
    let limits = VerifyLimits::default();
    let bytes = component_builder().encode();
    assert_eq!(
        verify_module(
            &bytes,
            &VerifyLimits {
                max_components: 0,
                ..limits
            }
        )
        .unwrap_err(),
        VerifyError::LimitExceeded("components")
    );
    assert_eq!(
        verify_module(
            &bytes,
            &VerifyLimits {
                max_component_fields: 0,
                ..limits
            }
        )
        .unwrap_err(),
        VerifyError::LimitExceeded("component fields")
    );

    let entry = MRVM_HEADER_LEN + (SectionKind::Components as usize - 1) * SECTION_ENTRY_LEN;
    let offset = read_u32(&bytes, entry + 4).unwrap() as usize;
    let section_len = read_u32(&bytes, entry + 8).unwrap();
    for len in 1..section_len {
        let mut truncated = bytes.clone();
        truncated[entry + 8..entry + 12].copy_from_slice(&len.to_le_bytes());
        fix_crc(&mut truncated);
        assert_eq!(
            verify_module(&truncated, &limits).unwrap_err(),
            VerifyError::InvalidComponentSchema
        );
    }
    let mut wrong_type = bytes;
    wrong_type[offset + 8] = ValTag::Bool as u8;
    fix_crc(&mut wrong_type);
    assert_eq!(
        verify_module(&wrong_type, &limits).unwrap_err(),
        VerifyError::InvalidComponentSchema
    );
}

fn fix_crc(bytes: &mut [u8]) {
    let end = bytes.len() - 4;
    let crc = crc32_ieee(&bytes[..end]);
    bytes[end..].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn code_limits_are_checked_before_sizing_flow_analysis() {
    let mut builder = ModuleBuilder::new();
    for name in ["first", "second"] {
        builder.add_function(
            name,
            FunctionFlags::NONE,
            0,
            0,
            1,
            vec![Inst::op(Op::PushUnit), Inst::op(Op::ReturnVal)],
        );
    }
    let bytes = builder.encode();
    let limits = VerifyLimits {
        max_function_instructions: 2,
        max_instructions: 4,
        ..Default::default()
    };
    let view = verify_module(&bytes, &limits).unwrap();
    let offset = view.functions.as_ptr() as usize - bytes.as_ptr() as usize + FUNCTION_HEADER_LEN;
    let patch = |start: u32, len: u32| {
        let mut copy = bytes.clone();
        copy[offset + 12..offset + 16].copy_from_slice(&start.to_le_bytes());
        copy[offset + 16..offset + 20].copy_from_slice(&len.to_le_bytes());
        fix_crc(&mut copy);
        copy
    };
    for (start, len) in [
        (8, 0),
        (8, 3),
        (1, 4),
        (8, 12),
        (8, u32::MAX - 3),
        (u32::MAX - 3, 8),
    ] {
        assert_eq!(
            verify_module(&patch(start, len), &limits).err(),
            Some(VerifyError::UnalignedCode { fn_index: 1 })
        );
    }
    assert_eq!(
        verify_module(&patch(4, 8), &limits).err(),
        Some(VerifyError::InvalidSectionTable)
    );
    let shared = patch(0, 8);
    verify_module(&shared, &limits).unwrap();
    for sample in [&shared, &bytes] {
        assert_eq!(
            verify_module(
                sample,
                &VerifyLimits {
                    max_instructions: 3,
                    ..limits
                }
            )
            .err(),
            Some(VerifyError::LimitExceeded("module instruction count"))
        );
        assert_eq!(
            verify_module(
                sample,
                &VerifyLimits {
                    max_function_instructions: 1,
                    ..limits
                }
            )
            .err(),
            Some(VerifyError::LimitExceeded("function code length"))
        );
    }
    assert_eq!(
        core::mem::size_of::<FlowState>() + core::mem::size_of::<u16>(),
        6
    );
}

#[test]
fn control_flow_requires_equal_stack_heights_and_executable_targets() {
    let verify = |code| {
        let mut builder = ModuleBuilder::new();
        builder.add_function("branch", FunctionFlags::NONE, 0, 0, 2, code);
        verify_module(&builder.encode(), &VerifyLimits::default()).err()
    };
    let push = Inst::op(Op::PushUnit);
    let ret = Inst::op(Op::Return);
    assert_eq!(
        verify(vec![push, Inst::new(Op::JumpIfTrue, 0, 3), push, ret]),
        Some(VerifyError::StackMismatch { fn_index: 0, pc: 3 })
    );
    assert_eq!(
        verify(vec![push, Inst::new(Op::Jump, 0, 0)]),
        Some(VerifyError::StackMismatch { fn_index: 0, pc: 0 })
    );
    let switch = Inst::op(Op::Switch);
    let arm = Inst::new(Op::CaseTarget, 0, 3);
    assert_eq!(verify(vec![push, switch, arm, ret]), None);
    assert!(matches!(
        verify(vec![push, switch, Inst::new(Op::CaseTarget, 0, 2), ret]),
        Some(VerifyError::JumpOutOfBounds { target: 2, .. })
    ));
    assert!(matches!(
        verify(vec![push, switch, arm, ret, Inst::new(Op::Jump, 0, 2)]),
        Some(VerifyError::JumpOutOfBounds { target: 2, .. })
    ));
    assert!(matches!(
        verify(vec![push, switch, arm, ret, arm]),
        Some(VerifyError::InvalidOpcode { pc: 4, .. })
    ));
}

#[test]
fn verifies_ecs_capability_operands_cursor_scope_and_truncation() {
    use mirui_schema::ecs::{BuiltinCompId, MAX_QUERY_CURSORS};
    let style = BuiltinCompId::Style.wire();
    let code = vec![
        Inst::new(Op::QueryOpen, 0, style),
        Inst::new(Op::QueryWithout, 0, BuiltinCompId::Hidden.wire()),
        Inst::new(Op::QueryNext, 0, 0),
        Inst::op(Op::Pop),
        Inst::new(Op::QueryClose, 0, 0),
        Inst::op(Op::Return),
    ];
    let encode = |caps, code| {
        let mut builder = ModuleBuilder::new().with_capabilities(caps);
        builder.add_function("query", FunctionFlags::NONE, 0, 0, 2, code);
        builder.encode()
    };
    let limits = VerifyLimits::default();
    let good = encode(CapabilityMask::ECS_SYSTEMS, code.clone());
    verify_module(&good, &limits).unwrap();
    for end in good.len() - 4..good.len() {
        assert!(verify_module(&good[..end], &limits).is_err());
    }
    for body in [
        code.clone(),
        vec![
            Inst::op(Op::PushUnit),
            Inst::op(Op::CmdDespawn),
            Inst::op(Op::Return),
        ],
    ] {
        assert!(matches!(
            verify_module(&encode(CapabilityMask::NONE, body), &limits),
            Err(VerifyError::CapabilityDenied { .. })
        ));
    }
    let denied = VerifyLimits {
        allowed_capabilities: CapabilityMask::UI_TREE,
        ..limits
    };
    assert!(matches!(
        verify_module(&good, &denied),
        Err(VerifyError::CapabilityDenied { .. })
    ));
    for (index, invalid) in [
        (0, Inst::new(Op::QueryOpen, MAX_QUERY_CURSORS, style)),
        (0, Inst::new(Op::QueryOpen, 0, u16::MAX)),
        (1, Inst::new(Op::QueryWithout, 1, style)),
        (2, Inst::new(Op::QueryNext, 1, 0)),
        (4, Inst::op(Op::Nop)),
        (2, Inst::new(Op::CmdInsertLocalComp, 0, 100)),
        (2, Inst::new(Op::CmdRemoveComp, 1, 100)),
    ] {
        let mut bad = code.clone();
        bad[index] = invalid;
        let bytes = encode(CapabilityMask::ECS_SYSTEMS, bad);
        let result = verify_module(&bytes, &limits);
        assert!(
            matches!(result, Err(VerifyError::InvalidOpcode { .. })),
            "{index}: {invalid:?}"
        );
    }
}

#[test]
fn verifier_checks_attachment_and_field_operands() {
    let limits = VerifyLimits::default();
    for (type_id, init_fn_idx) in [(1, u16::MAX), (0, 2), (0, 0)] {
        let mut builder = component_builder();
        builder.add_function(
            "wrong_arity",
            FunctionFlags::EFFECT,
            0,
            0,
            0,
            vec![Inst::op(Op::Return)],
        );
        let spawn_fn = builder.add_function_slots(
            "spawn",
            FunctionFlags::NONE,
            FunctionSlots {
                param_slots: 1,
                ret_slots: 1,
                local_slots: 1,
                max_stack: 1,
            },
            vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::Ret)],
        );
        builder.add_blueprint(vec![
            BlueprintOp::SpawnNative { fn_idx: spawn_fn },
            BlueprintOp::AttachLocalComponent {
                type_id,
                init_fn_idx,
            },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        assert_eq!(
            verify_module(&builder.encode(), &limits).unwrap_err(),
            VerifyError::InvalidBlueprint
        );
    }
    for op in [Op::LocalCompLoadField, Op::LocalCompStoreField] {
        for (type_id, field_idx) in [(1, 0), (0, 1)] {
            let mut builder = component_builder();
            let mut code = vec![Inst::new(Op::LoadLocal, 0, 0)];
            if op == Op::LocalCompStoreField {
                code.push(Inst::op(Op::PushUnit));
            }
            code.push(Inst::new(op, field_idx, type_id));
            code.push(Inst::op(if op == Op::LocalCompStoreField {
                Op::Return
            } else {
                Op::ReturnVal
            }));
            builder.add_function("field_access", FunctionFlags::EFFECT, 1, 1, 2, code);
            assert_eq!(
                verify_module(&builder.encode(), &limits).unwrap_err(),
                VerifyError::InvalidLocalComponentField { type_id, field_idx }
            );
        }
    }
}
