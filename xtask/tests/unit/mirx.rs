use super::*;
use mirx::image::{ColorFormat, FlatImageAsset};
use mirx::{Document, PrimaryHints};
use std::borrow::Cow;

fn encode_chunks(chunks: &[(u16, u16, &[u8])]) -> Vec<u8> {
    const HEADER_LEN: usize = 44;
    const ENTRY_LEN: usize = 16;

    let payload_start = HEADER_LEN + chunks.len() * ENTRY_LEN;
    let payload_len: usize = chunks.iter().map(|(_, _, payload)| payload.len()).sum();
    let file_len = payload_start + payload_len;
    let mut bytes = vec![0; file_len];

    bytes[..4].copy_from_slice(b"MIRX");
    bytes[4] = 1;
    bytes[6] = 1;
    bytes[8..10].copy_from_slice(&(chunks.len() as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&(HEADER_LEN as u32).to_le_bytes());
    bytes[16..20].copy_from_slice(&(file_len as u32).to_le_bytes());
    if let Some((chunk_type, _, _)) = chunks.first() {
        bytes[20..22].copy_from_slice(&chunk_type.to_le_bytes());
    }
    let header_crc = crc32(&bytes[..40]);
    bytes[40..44].copy_from_slice(&header_crc.to_le_bytes());

    let mut payload_offset = payload_start;
    for (index, (chunk_type, flags, payload)) in chunks.iter().enumerate() {
        let entry = HEADER_LEN + index * ENTRY_LEN;
        bytes[entry..entry + 2].copy_from_slice(&chunk_type.to_le_bytes());
        bytes[entry + 2..entry + 4].copy_from_slice(&flags.to_le_bytes());
        bytes[entry + 4..entry + 8].copy_from_slice(&(payload_offset as u32).to_le_bytes());
        bytes[entry + 8..entry + 12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes[payload_offset..payload_offset + payload.len()].copy_from_slice(payload);
        payload_offset += payload.len();
    }

    bytes
}

const fn relocatable_policy() -> RawChunkPolicy {
    RawChunkPolicy {
        relocation: RelocationAssumption::AssumeRelocatable,
        critical_semantics: CriticalAssumption::Infer,
        reserved_flag_bits: ReservedBitsPolicy::Reject,
    }
}

fn set_primary(bytes: &mut [u8], chunk_type: ChunkType, hints: PrimaryHints) {
    bytes[20..22].copy_from_slice(&chunk_type.raw().to_le_bytes());
    bytes[22..24].copy_from_slice(&hints.sample_layout().raw().to_le_bytes());
    bytes[24..28].copy_from_slice(&hints.width().to_le_bytes());
    bytes[28..32].copy_from_slice(&hints.height().to_le_bytes());
    bytes[32..36].copy_from_slice(&hints.stride().to_le_bytes());
    let checksum = crc32(&bytes[..40]);
    bytes[40..44].copy_from_slice(&checksum.to_le_bytes());
}

fn clear_primary(bytes: &mut [u8]) {
    bytes[20..36].fill(0);
    let checksum = crc32(&bytes[..40]);
    bytes[40..44].copy_from_slice(&checksum.to_le_bytes());
}

#[test]
fn chunk_report_has_stable_indices_occurrences_flags_sizes_and_checksums() {
    let custom = ChunkType::new(0xbeef).unwrap();
    let mut bytes = encode_chunks(&[
        (ChunkType::META.raw(), 0, b"one"),
        (custom.raw(), 0x8000, b"custom"),
        (ChunkType::META.raw(), 2, b"two"),
    ]);
    let hints = PrimaryHints::new(mirx::image::SampleLayout::NONE, 12, 8, 0);
    set_primary(&mut bytes, ChunkType::META, hints);

    let report = inspect_bytes(&bytes).unwrap();
    assert!(report.starts_with("layout=chunk logical_size="));
    assert!(report.contains(
        "primary=index:0 type:0x0010(META) sample_layout=0x00ff width=12 height=8 stride=0\n"
    ));
    assert!(report.contains("chunks=3\n"));
    assert!(report.contains(&format!(
        "index=0 type=0x0010(META) occurrence=0 flags=0x0000 size=3 crc32=0x{:08x}\n",
        crc32(b"one")
    )));
    assert!(report.contains(&format!(
        "index=1 type=0xbeef(CUSTOM) occurrence=0 flags=0x8000 size=6 crc32=0x{:08x}\n",
        crc32(b"custom")
    )));
    assert!(report.contains(&format!(
        "index=2 type=0x0010(META) occurrence=1 flags=0x0002 size=3 crc32=0x{:08x}\n",
        crc32(b"two")
    )));
}

#[test]
fn flat_and_trailing_bytes_are_reported_without_chunk_rows() {
    let mut bytes = Document::new_flat(FlatImageAsset::new(
        2,
        1,
        ColorFormat::A8,
        ColorFormat::A8.minimum_stride(2).unwrap(),
        Cow::Borrowed(&[1, 2]),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();
    bytes.extend_from_slice(b"tail");

    let report = inspect_bytes(&bytes).unwrap();
    assert!(report.contains("layout=flat"));
    assert!(report.contains("trailing_size=4"));
    assert!(report.contains("primary=flat sample_layout=0x0023 width=2 height=1 stride=2\n"));
    assert!(report.ends_with("chunks=0\n"));
}

#[test]
fn malformed_input_and_wrong_arguments_return_contextual_errors() {
    assert!(inspect_bytes(b"not mirx").unwrap_err().contains("BadMagic"));
    assert_eq!(run(&["inspect".into()]).unwrap_err().to_string(), usage());
    assert_eq!(run(&["unknown".into()]).unwrap_err().to_string(), usage());
}

#[test]
fn validation_separates_container_compliance_from_known_payloads() {
    let mut malformed_meta = encode_chunks(&[(ChunkType::META.raw(), 0, b"bad")]);
    clear_primary(&mut malformed_meta);

    assert_eq!(
        validate_bytes(&malformed_meta, false),
        Ok("valid container\n".into())
    );
    let error = validate_bytes(&malformed_meta, true).unwrap_err();
    assert!(error.contains("chunk index=0"));
    assert!(error.contains("type=0x0010(META)"));
    assert!(error.contains("Meta(UnsupportedVersion"), "{error}");

    let mut legacy_hints = encode_chunks(&[(ChunkType::META.raw(), 0, b"bad")]);
    set_primary(&mut legacy_hints, ChunkType::META, PrimaryHints::ZERO);
    let report = validate_bytes(&legacy_hints, false).unwrap();
    assert!(report.contains("warning: LegacyZeroPrimaryHints"));
    assert!(report.ends_with("valid container\n"));
}

#[test]
fn validation_rejects_trailing_and_structurally_invalid_sources() {
    let valid = Document::new_flat(FlatImageAsset::new(
        1,
        1,
        ColorFormat::A8,
        1,
        Cow::Borrowed(&[7]),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();
    assert_eq!(
        validate_bytes(&valid, true),
        Ok("valid container and known payloads\n".into())
    );

    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(
        validate_bytes(&trailing, false)
            .unwrap_err()
            .contains("TrailingBytes")
    );
    assert!(
        validate_bytes(b"MIRX", false)
            .unwrap_err()
            .contains("Truncated")
    );
}

#[test]
fn extraction_returns_exact_payload_and_checks_type_and_crc_guards() {
    let custom = ChunkType::new(0xbeef).unwrap();
    let bytes = encode_chunks(&[
        (ChunkType::META.raw(), 0, b"first"),
        (custom.raw(), 0, b"second"),
    ]);
    let expected_crc = crc32(b"second");

    assert_eq!(
        extract_payload(&bytes, 1, Some(custom), Some(expected_crc)),
        Ok(b"second".as_slice())
    );
    assert!(
        extract_payload(&bytes, 1, Some(ChunkType::META), None)
            .unwrap_err()
            .contains("type mismatch")
    );
    assert!(
        extract_payload(&bytes, 1, None, Some(expected_crc ^ 1))
            .unwrap_err()
            .contains("CRC mismatch")
    );
    assert!(
        extract_payload(&bytes, 2, None, None)
            .unwrap_err()
            .contains("index out of bounds")
    );
}

#[test]
fn numeric_guards_accept_decimal_and_prefixed_hex() {
    assert_eq!(parse_chunk_type("16").unwrap(), ChunkType::META);
    assert_eq!(parse_chunk_type("0x0010").unwrap(), ChunkType::META);
    assert_eq!(parse_u32("0xdeadbeef", "CRC").unwrap(), 0xdead_beef);
    assert!(parse_chunk_type("0").is_err());
    assert!(parse_u16("65536", "chunk type").is_err());
    assert!(parse_usize("not-a-number", "index").is_err());
}

#[test]
fn raw_insert_and_guarded_replace_rewrite_exact_selected_payloads() {
    let custom = ChunkType::new(0xbeef).unwrap();
    let inserted = insert_raw_bytes(
        encode_chunks(&[]),
        custom,
        ChunkFlags::NONE,
        b"first".to_vec(),
        relocatable_policy(),
        &[],
    )
    .unwrap();
    let inserted_reader = Reader::open(&inserted).unwrap();
    let inserted_chunk = inserted_reader.chunks().next().unwrap();
    assert_eq!(inserted_chunk.chunk_type(), custom);
    assert_eq!(inserted_chunk.payload(), b"first");

    let mut source = encode_chunks(&[(custom.raw(), 0, b"old")]);
    clear_primary(&mut source);
    let old_crc = crc32(b"old");
    let replaced = replace_raw_bytes(
        source.clone(),
        0,
        Some(custom),
        Some(old_crc),
        b"new".to_vec(),
        relocatable_policy(),
        &[],
    )
    .unwrap();
    assert_eq!(
        Reader::open(&replaced)
            .unwrap()
            .chunks()
            .next()
            .unwrap()
            .payload(),
        b"new"
    );
    assert!(
        replace_raw_bytes(
            source,
            0,
            Some(ChunkType::META),
            Some(old_crc),
            b"ignored".to_vec(),
            relocatable_policy(),
            &[],
        )
        .unwrap_err()
        .contains("type mismatch")
    );

    let mut critical_source =
        encode_chunks(&[(custom.raw(), ChunkFlags::CRITICAL.bits(), b"critical")]);
    clear_primary(&mut critical_source);
    let critical_policy = RawChunkPolicy {
        relocation: RelocationAssumption::AssumeRelocatable,
        critical_semantics: CriticalAssumption::AssumeCriticalUnderstood,
        reserved_flag_bits: ReservedBitsPolicy::Reject,
    };
    assert!(
        replace_raw_bytes(
            critical_source.clone(),
            0,
            None,
            None,
            b"new".to_vec(),
            critical_policy,
            &[],
        )
        .unwrap_err()
        .contains("requires --expect-type")
    );
    let replaced_critical = replace_raw_bytes(
        critical_source,
        0,
        Some(custom),
        Some(crc32(b"critical")),
        b"new-critical".to_vec(),
        critical_policy,
        &[],
    )
    .unwrap();
    let raw_policy = [SourcePolicy {
        chunk_type: custom,
        policy: critical_policy,
    }];
    let reopened = Document::open_with(
        &replaced_critical,
        &OpenOptions::host().with_source_policies(&raw_policy),
    )
    .unwrap();
    assert_eq!(
        reopened.chunks().next().unwrap().payload_bytes().unwrap(),
        b"new-critical"
    );
}

#[test]
fn raw_policy_options_are_explicit_and_mutually_exclusive() {
    let mut args = RawPolicyArgs::default();
    assert!(args.apply_option("--assume-relocatable").unwrap());
    assert!(args.apply_option("--assume-critical-understood").unwrap());
    assert!(args.apply_option("--preserve-reserved-flags").unwrap());
    assert!(
        args.apply_value_option("--assume-relocatable-type", "0xbeef")
            .unwrap()
    );
    assert!(
        args.apply_value_option("--assume-critical-type", "0xcafe")
            .unwrap()
    );
    assert_eq!(
        args.selected_policy(),
        RawChunkPolicy {
            relocation: RelocationAssumption::AssumeRelocatable,
            critical_semantics: CriticalAssumption::AssumeCriticalUnderstood,
            reserved_flag_bits: ReservedBitsPolicy::Preserve,
        }
    );
    let source_policies = args.source_policies();
    assert_eq!(source_policies.len(), 2);
    assert_eq!(source_policies[0].chunk_type.raw(), 0xbeef);
    assert_eq!(
        source_policies[1].policy.critical_semantics,
        CriticalAssumption::AssumeCriticalUnderstood
    );

    let mut conflicting = RawPolicyArgs::default();
    conflicting
        .apply_option("--normalize-reserved-flags")
        .unwrap();
    assert!(
        conflicting
            .apply_option("--preserve-reserved-flags")
            .is_err()
    );
    assert!(!conflicting.apply_option("--payload").unwrap());
}

#[test]
fn remove_move_and_primary_edits_use_guarded_table_indices() {
    let custom = ChunkType::new(0xbeef).unwrap();
    let policy = relocatable_policy();
    let mut source = encode_chunks(&[
        (custom.raw(), 0, b"a"),
        (custom.raw(), 0, b"b"),
        (custom.raw(), 0, b"c"),
    ]);
    clear_primary(&mut source);

    let moved = move_chunk_bytes(
        source.clone(),
        2,
        MovePosition::Before(0),
        Some(custom),
        Some(crc32(b"c")),
        policy,
        &[],
    )
    .unwrap();
    assert_eq!(
        Reader::open(&moved)
            .unwrap()
            .chunks()
            .map(|chunk| chunk.payload())
            .collect::<Vec<_>>(),
        [b"c".as_slice(), b"a".as_slice(), b"b".as_slice()]
    );

    let removed = remove_chunk_bytes(
        source.clone(),
        1,
        Some(custom),
        Some(crc32(b"b")),
        policy,
        &[],
    )
    .unwrap();
    assert_eq!(
        Reader::open(&removed)
            .unwrap()
            .chunks()
            .map(|chunk| chunk.payload())
            .collect::<Vec<_>>(),
        [b"a".as_slice(), b"c".as_slice()]
    );

    let hints = PrimaryHints::new(mirx::image::SampleLayout::new(0xfedc), 320, 240, 640);
    let selected = set_primary_bytes(
        source,
        2,
        Some(hints),
        Some(custom),
        Some(crc32(b"c")),
        policy,
        &[],
    )
    .unwrap();
    let selected_reader = Reader::open(&selected).unwrap();
    assert_eq!(selected_reader.primary_hints(), hints);
    assert_eq!(selected_reader.primary().unwrap().payload(), b"c");

    let cleared =
        clear_primary_bytes(selected, Some(custom), Some(crc32(b"c")), policy, &[]).unwrap();
    assert!(Reader::open(&cleared).unwrap().primary().is_none());

    let other = ChunkType::new(0xcafe).unwrap();
    let mut mixed = encode_chunks(&[(custom.raw(), 0, b"left"), (other.raw(), 0, b"right")]);
    clear_primary(&mut mixed);
    let source_policies = [SourcePolicy {
        chunk_type: custom,
        policy,
    }];
    let mixed = set_primary_bytes(
        mixed,
        1,
        Some(hints),
        Some(other),
        Some(crc32(b"right")),
        policy,
        &source_policies,
    )
    .unwrap();
    assert_eq!(
        Reader::open(&mixed).unwrap().primary().unwrap().payload(),
        b"right"
    );
}

#[test]
fn move_target_and_primary_hint_syntax_reject_ambiguous_input() {
    let mut position = None;
    set_move_position(&mut position, MovePosition::Before(1)).unwrap();
    assert!(set_move_position(&mut position, MovePosition::After(2)).is_err());
    assert_eq!(
        parse_primary_hints("0x23,320,240,0x140").unwrap(),
        PrimaryHints::new(mirx::image::SampleLayout::A8, 320, 240, 320)
    );
    assert!(parse_primary_hints("0x23,320,240").is_err());
    assert!(parse_primary_hints("0x23,320,240,320,extra").is_err());
    assert_eq!(
        parse_primary_hints("0x110,320,240,320")
            .unwrap()
            .sample_layout(),
        mirx::image::SampleLayout::NV12,
    );
    assert!(parse_primary_hints("0x10000,320,240,320").is_err());
}

#[test]
fn file_replacement_uses_a_flushed_sibling_and_preserves_permissions() {
    let dir = mirui_test_support::temp::TempDir::new("mirx-atomic-replace");
    let path = dir.write("target.bin", b"before");
    let permissions = fs::metadata(&path).unwrap().permissions();

    replace_file_atomically(&path, b"after").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"after");
    assert_eq!(fs::metadata(&path).unwrap().permissions(), permissions);
}
