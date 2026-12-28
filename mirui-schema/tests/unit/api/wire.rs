use super::*;
#[cfg(feature = "alloc")]
use crate::api::WidgetDesc;
use crate::api::{
    ApiDescription, Caps, FieldDesc, FieldFlags, FnDesc, ModelDesc, ModelFlags, ModuleDesc,
    ParamDesc, Receiver, Shape, TyRef, TypeDesc, TypeKind, TypePath,
};
#[cfg(feature = "alloc")]
use crate::widget::DefaultStyle;

const SAMPLE: ApiDescription = ApiDescription {
    namespace: "sample_ext",
    mount: "",
    version: 7,
    types: &[TypeDesc {
        name: "Reading",
        generics: &[],
        kind: TypeKind::Struct {
            shape: Shape::Named,
            fields: &[FieldDesc::new("raw", TyRef::I32)],
        },
        derives: crate::api::Derives::COPY,
    }],
    modules: &[ModuleDesc {
        path: "",
        consts: &[],
        fns: &[FnDesc {
            name: "ping",
            receiver: Receiver::None,
            params: &[ParamDesc {
                name: "x",
                ty: TyRef::U32,
            }],
            ret: TyRef::Bool,
            caps: Caps::READ_WORLD,
            is_const: false,
            erased: &[],
        }],
    }],
    models: &[
        ModelDesc {
            name: "Child",
            generics: &[],
            fields: &[FieldDesc {
                name: "brightness",
                ty: TyRef::U8,
                flags: FieldFlags::OBSERVED,
            }],
            methods: &[],
            constructors: &[],
            prepared: &[],
            flags: ModelFlags::NONE,
        },
        ModelDesc {
            name: "Root",
            generics: &[],
            fields: &[FieldDesc {
                name: "display",
                ty: TyRef::Named(TypePath::new("sample_ext", "Child")),
                flags: FieldFlags::OWNED_CHILD,
            }],
            methods: &[],
            constructors: &[],
            prepared: &[],
            flags: ModelFlags::HOST_SINGLETON,
        },
    ],
    ..ApiDescription::EMPTY
}
.sealed();

#[cfg(feature = "alloc")]
fn ieee_crc32(data: &[u8]) -> u32 {
    !update_crc32(u32::MAX, data)
}

#[test]
fn encode_window_matches_full_encode_for_all_chunk_sizes() {
    #[cfg(feature = "alloc")]
    let full = encode(&SAMPLE);

    let mut probe = [0u8; 0];
    let head = encode_window(&SAMPLE, 0, &mut probe);
    assert_eq!(head.written, 0);
    assert!(head.total_len > 16);

    #[cfg(feature = "alloc")]
    {
        assert_eq!(head.total_len as usize, full.len());
        assert_eq!(head.crc32, ieee_crc32(&full));

        for chunk_size in [1usize, 3, 7, 13, 64, 512] {
            let mut reassembled = alloc::vec::Vec::new();
            let mut offset = 0u32;
            let mut buf = alloc::vec![0u8; chunk_size];
            while (offset as usize) < full.len() {
                let res = encode_window(&SAMPLE, offset, &mut buf);
                assert_eq!(res.total_len, full.len() as u32);
                assert_eq!(res.crc32, head.crc32);
                assert!(res.written > 0);
                reassembled.extend_from_slice(&buf[..res.written]);
                offset += res.written as u32;
            }
            assert_eq!(reassembled, full);
        }

        // Past-EOF offset writes 0 bytes while preserving total_len and crc32.
        let mut tail = [0xAAu8; 16];
        let past = encode_window(&SAMPLE, head.total_len + 10, &mut tail);
        assert_eq!(past.written, 0);
        assert_eq!(past.total_len, head.total_len);
        assert_eq!(past.crc32, head.crc32);
        assert_eq!(tail, [0xAAu8; 16]);
    }
}

#[cfg(feature = "alloc")]
#[test]
fn flags_round_trip_and_change_fingerprint() {
    let encoded = encode(&SAMPLE);
    let decoded = decode(&encoded).expect("valid v2 api description");
    assert_eq!(*decoded, SAMPLE);
    assert_eq!(decoded.models[0].fields[0].flags, FieldFlags::OBSERVED);
    assert_eq!(decoded.models[1].fields[0].flags, FieldFlags::OWNED_CHILD);
    assert_eq!(decoded.models[1].flags, ModelFlags::HOST_SINGLETON);

    let mut non_singleton = SAMPLE;
    let mut models = SAMPLE.models.to_vec();
    models[1].flags = ModelFlags::NONE;
    non_singleton.models = alloc::boxed::Box::leak(models.into_boxed_slice());
    let non_singleton = non_singleton.sealed();
    assert_ne!(non_singleton.fingerprint, SAMPLE.fingerprint);

    let mut unobserved = SAMPLE;
    let mut models2 = SAMPLE.models.to_vec();
    let mut fields = SAMPLE.models[0].fields.to_vec();
    fields[0].flags = FieldFlags::NONE;
    models2[0].fields = alloc::boxed::Box::leak(fields.into_boxed_slice());
    unobserved.models = alloc::boxed::Box::leak(models2.into_boxed_slice());
    let unobserved = unobserved.sealed();
    assert_ne!(unobserved.fingerprint, SAMPLE.fingerprint);
}

#[cfg(feature = "alloc")]
#[test]
fn decode_checked_rejects_malformed_and_oversized_inputs() {
    let valid = encode(&SAMPLE);

    // Bad magic
    assert_eq!(decode(b"NOPE____"), Err(WireError::BadMagic));

    // Old format version (1)
    let mut old_ver = valid.clone();
    old_ver[8..10].copy_from_slice(&1u16.to_le_bytes());
    assert_eq!(decode(&old_ver), Err(WireError::UnsupportedVersion(1)));

    // Input too large
    let small_limit = DecodeLimits {
        max_wire_bytes: valid.len() - 1,
        ..DecodeLimits::DEFAULT
    };
    assert_eq!(
        decode_checked(&valid, small_limit),
        Err(WireError::InputTooLarge {
            len: valid.len(),
            max: valid.len() - 1,
        })
    );

    // Budget exceeded
    let tiny_budget = DecodeLimits {
        max_decoded_bytes: 16,
        ..DecodeLimits::DEFAULT
    };
    assert_eq!(
        decode_checked(&valid, tiny_budget),
        Err(WireError::BudgetExceeded { max: 16 })
    );

    // List too long
    let tiny_list = DecodeLimits {
        max_list_len: 1,
        ..DecodeLimits::DEFAULT
    };
    assert_eq!(
        decode_checked(&valid, tiny_list),
        Err(WireError::ListTooLong { len: 2, max: 1 })
    );

    // Trailing bytes
    let mut trailing = valid.clone();
    trailing.push(0);
    assert_eq!(decode(&trailing), Err(WireError::TrailingBytes));

    // Fingerprint mismatch (flip last bit of stored fingerprint)
    let mut bad_fp = valid.clone();
    // Header: 8 magic + 2 ver + 4 ns_len + 10 ns + 4 mount_len + 0 mount + 4 version = 32
    bad_fp[32] ^= 1;
    assert_eq!(decode(&bad_fp), Err(WireError::Fingerprint));

    // Every truncation prefix must return Err without panicking.
    for cut in 0..valid.len() {
        assert!(
            decode(&valid[..cut]).is_err(),
            "prefix of length {cut} must fail"
        );
    }
}

#[cfg(feature = "alloc")]
#[test]
fn decode_checked_enforces_type_nesting_depth_limit() {
    // Construct a minimal wire buffer whose first resource type is 40 nested Options.
    let mut buf = alloc::vec::Vec::new();
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&crate::api::API_FORMAT_VERSION.to_le_bytes());
    // namespace = "a", mount = ""
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.push(b'a');
    buf.extend_from_slice(&0u32.to_le_bytes());
    // version = 1, fingerprint = 0
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes());
    // types, impls, modules, aliases, type_aliases: 5 empty lists
    for _ in 0..5 {
        buf.extend_from_slice(&0u32.to_le_bytes());
    }
    // resources: 1 item whose TyRef is 40 nested TyRef::Option(tag 18) -> Unit(tag 0)
    buf.extend_from_slice(&1u32.to_le_bytes());
    for _ in 0..40 {
        buf.push(18);
    }
    buf.push(0);
    buf.push(0);
    buf.push(0);

    assert_eq!(
        decode(&buf),
        Err(WireError::NestingTooDeep { max: MAX_TY_DEPTH })
    );
}

#[cfg(feature = "alloc")]
#[test]
fn decode_checked_rejects_duplicate_widget() {
    let dup_widget = WidgetDesc {
        name: "Dup",
        default_style: DefaultStyle::Plain,
        can_spawn: false,
        can_insert: false,
        props: &[],
    };
    let mut api = SAMPLE;
    api.widgets = alloc::boxed::Box::leak(alloc::vec![dup_widget, dup_widget].into_boxed_slice());
    let encoded = encode(&api.sealed());
    assert_eq!(decode(&encoded), Err(WireError::DuplicateWidget));
}
