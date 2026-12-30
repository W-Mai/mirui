use super::*;
use alloc::vec;
use mirui_schema::event::EventId;

fn add_dummy_spawn(builder: &mut ModuleBuilder) -> u16 {
    builder.add_function_slots(
        "spawn",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 1,
            ret_slots: 1,
            local_slots: 1,
            max_stack: 1,
        },
        vec![Inst::new(Op::LoadLocal, 0, 0), Inst::op(Op::Ret)],
    )
}

fn widget(spawn_fn: u16, op: BlueprintOp) -> Vec<BlueprintOp> {
    vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_fn },
        op,
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]
}

/// A described event binding carries its option functions after the
/// capture functions; only a described event's binding may have them.
#[test]
fn event_options_round_trip_on_described_bindings_only() {
    let captures = || {
        let mut captures = EventCaptures::new(true, 1, [0; 4]);
        captures.option_count = 2;
        captures.options[..2].copy_from_slice(&[0, 0]);
        captures
    };
    let build = |event_id: u16| {
        let mut builder = ModuleBuilder::new();
        let dep = builder.add_native_dependency("mirui", 0, 0);
        builder.add_native_import(dep, 3, 3, 0);
        builder.add_function(
            "arg",
            FunctionFlags::EFFECT,
            0,
            0,
            1,
            vec![Inst::op(Op::PushUnit), Inst::op(Op::ReturnVal)],
        );
        let spawn_fn = add_dummy_spawn(&mut builder);
        builder.add_blueprint(widget(
            spawn_fn,
            BlueprintOp::BindEvent {
                event_id,
                fn_idx: 0,
                captures: Some(captures()),
            },
        ));
        builder.encode()
    };
    let bytes = build(ModuleEventSchema::NATIVE_BIND_BASE);
    let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
    let mut stream = view.blueprint_stream(0).unwrap();
    stream.next().unwrap().unwrap();
    let Some(Ok(BlueprintOp::BindEvent { captures: read, .. })) = stream.next() else {
        panic!("expected an event binding")
    };
    assert_eq!(read, Some(captures()));
    assert_eq!(read.unwrap().options(), &[0, 0]);
    assert!(verify_module(&build(EventId::Tap as u16), &VerifyLimits::default()).is_err());
}

/// A capture record follows an event binding's other functions; the
/// verifier holds its function's results and the handler's parameters
/// to the record's slot count.
#[test]
fn event_capture_records_round_trip_and_match_their_handler() {
    let captures = |slots: u8| {
        let mut captures = EventCaptures::new(false, 0, [0; 4]);
        captures.record_fn = 1;
        captures.record_slots = slots;
        captures
    };
    let build = |record_rets: u16, handler_params: u16| {
        let mut builder = ModuleBuilder::new();
        let slots = |param_slots, ret_slots| FunctionSlots {
            param_slots,
            ret_slots,
            local_slots: param_slots,
            max_stack: ret_slots.max(1),
        };
        let code = |n: u16| {
            let mut code = vec![Inst::op(Op::PushUnit); usize::from(n)];
            code.push(Inst::op(Op::Return));
            code
        };
        builder.add_function_slots(
            "on",
            FunctionFlags::EVENT,
            slots(handler_params, 0),
            code(0),
        );
        builder.add_function_slots(
            "record",
            FunctionFlags::NONE,
            slots(0, record_rets),
            code(record_rets),
        );
        let spawn_fn = add_dummy_spawn(&mut builder);
        builder.add_blueprint(widget(
            spawn_fn,
            BlueprintOp::BindEvent {
                event_id: ModuleEventSchema::NATIVE_BIND_BASE,
                fn_idx: 0,
                captures: Some(captures(6)),
            },
        ));
        let dep = builder.add_native_dependency("mirui", 0, 0);
        builder.add_native_import(dep, 3, 1, 0);
        builder.encode()
    };
    let bytes = build(6, 6);
    let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
    let mut stream = view.blueprint_stream(0).unwrap();
    stream.next().unwrap().unwrap();
    let Some(Ok(BlueprintOp::BindEvent { captures: read, .. })) = stream.next() else {
        panic!("expected an event binding")
    };
    assert_eq!(read, Some(captures(6)));
    // The record function returns other than six slots; the handler
    // takes other than six.
    assert!(verify_module(&build(5, 6), &VerifyLimits::default()).is_err());
    assert!(verify_module(&build(6, 0), &VerifyLimits::default()).is_err());
}

#[test]
fn transform_3d_round_trips_through_constants_and_temporary_arena() {
    use crate::val::TempArena;
    use mirui::types::{Fixed, Transform3D};

    let matrix = Transform3D::rotate_y_perspective(25.into(), 120.into())
        .compose(&Transform3D::translate(Fixed::HALF, Fixed::ONE));
    let mut builder = ModuleBuilder::new();
    let val = builder.add_const_blob(Val::encode_transform_3d(matrix));
    let index = builder.add_const(val);
    let bytes = builder.encode();
    let bytes =
        append_bundle_assets(&bytes, &[(BundleAssetKind::Image, "asset", 1, 0, None)]).unwrap();
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(&bytes, &limits).unwrap();
    let mut arena = TempArena::new();
    assert_eq!(core::mem::size_of::<Val>(), 8);
    assert_eq!(
        view.get_const(index)
            .unwrap()
            .as_transform_3d(view, &arena)
            .unwrap(),
        matrix
    );
    let temporary = arena.alloc_transform_3d(matrix).unwrap();
    assert_eq!(temporary.as_transform_3d(view, &arena).unwrap(), matrix);
    arena.reset();
    assert!(temporary.as_transform_3d(view, &arena).is_err());
}

#[test]
fn preview_desc_physical_display_metadata_round_trips_and_validates() {
    let build_with_meta = |meta: PreviewDisplayMeta| {
        let mut builder = ModuleBuilder::new();
        let spawn_fn = add_dummy_spawn(&mut builder);
        let bp = builder.add_blueprint(vec![
            BlueprintOp::SpawnNative { fn_idx: spawn_fn },
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]);
        builder.add_preview(
            "curved_panel",
            "Curved HiDPI",
            bp,
            240,
            240,
            Some("dark"),
            Some("en-US"),
            None,
            meta,
        );
        builder.encode()
    };

    let full_meta = PreviewDisplayMeta {
        scale_q8: 512,
        screen_radius: 34,
        screen_insets: [1, 2, 3, 4],
        safe_insets: Some([12, 10, 14, 10]),
        color_format: Some(3),
    };
    let bytes = build_with_meta(full_meta);
    let view = verify_module(&bytes, &VerifyLimits::default()).expect("valid preview desc");
    assert_eq!(view.preview_count(), 1);
    let desc = view.get_preview(0).expect("preview 0");
    assert_eq!(desc.width, 240);
    assert_eq!(desc.height, 240);
    assert_eq!(desc.scale_q8, 512);
    assert_eq!(desc.screen_radius, 34);
    assert_eq!(desc.screen_insets, [1, 2, 3, 4]);
    assert_eq!(desc.safe_insets_opt(), Some([12, 10, 14, 10]));
    assert_eq!(desc.color_format_opt(), Some(3));

    // Default metadata (unspecified scale / safe_insets / format)
    let default_bytes = build_with_meta(PreviewDisplayMeta::default());
    let default_view =
        verify_module(&default_bytes, &VerifyLimits::default()).expect("default preview desc");
    let d0 = default_view.get_preview(0).expect("default preview 0");
    assert_eq!(d0.scale_q8, 0);
    assert_eq!(d0.safe_insets_opt(), None);
    assert_eq!(d0.color_format_opt(), None);

    // Invalid scale_q8 (< 64 or > 2048) must be rejected by the verifier
    assert!(
        verify_module(
            &build_with_meta(PreviewDisplayMeta {
                scale_q8: 63,
                ..PreviewDisplayMeta::default()
            }),
            &VerifyLimits::default()
        )
        .is_err()
    );
    assert!(
        verify_module(
            &build_with_meta(PreviewDisplayMeta {
                scale_q8: 2049,
                ..PreviewDisplayMeta::default()
            }),
            &VerifyLimits::default()
        )
        .is_err()
    );

    // Invalid color_format (> 4) must be rejected by the verifier
    assert!(
        verify_module(
            &build_with_meta(PreviewDisplayMeta {
                color_format: Some(9),
                ..PreviewDisplayMeta::default()
            }),
            &VerifyLimits::default()
        )
        .is_err()
    );

    // Unknown PreviewDesc::flags bit (0x80) and misaligned Previews section must be rejected
    // (recompute trailing CRC-32 so the verifier actually reaches section validation).
    let find_previews_entry = |buf: &[u8]| -> (usize, usize) {
        let sec_count = usize::from(u16::from_le_bytes([
            buf[MRVM_HEADER_LEN - 4],
            buf[MRVM_HEADER_LEN - 3],
        ]));
        for i in 0..sec_count {
            let entry = MRVM_HEADER_LEN + i * SECTION_ENTRY_LEN;
            if u16::from_le_bytes([buf[entry], buf[entry + 1]]) == SectionKind::Previews as u16 {
                let off = u32::from_le_bytes([
                    buf[entry + 4],
                    buf[entry + 5],
                    buf[entry + 6],
                    buf[entry + 7],
                ]) as usize;
                let len = u32::from_le_bytes([
                    buf[entry + 8],
                    buf[entry + 9],
                    buf[entry + 10],
                    buf[entry + 11],
                ]) as usize;
                assert_eq!(len, PreviewDesc::LEN);
                return (entry, off);
            }
        }
        panic!("missing Previews section entry");
    };
    let reseal_crc = |buf: &mut [u8]| {
        let body_len = buf.len() - 4;
        let crc = crc32_ieee(&buf[..body_len]);
        buf[body_len..].copy_from_slice(&crc.to_le_bytes());
    };

    let mut bad_flags = build_with_meta(full_meta);
    let (_, sec_off) = find_previews_entry(&bad_flags);
    // Byte 36 inside PreviewDesc is `flags`
    bad_flags[sec_off + 36] |= 0x80;
    reseal_crc(&mut bad_flags);
    assert!(matches!(
        verify_module(&bad_flags, &VerifyLimits::default()),
        Err(VerifyError::InvalidSectionTable)
    ));

    let mut bad_len = build_with_meta(full_meta);
    let (entry_pos, _) = find_previews_entry(&bad_len);
    bad_len[entry_pos + 8..entry_pos + 12]
        .copy_from_slice(&((PreviewDesc::LEN - 1) as u32).to_le_bytes());
    reseal_crc(&mut bad_len);
    assert!(matches!(
        verify_module(&bad_len, &VerifyLimits::default()),
        Err(VerifyError::InvalidSectionTable)
    ));
}
