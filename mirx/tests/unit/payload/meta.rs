use alloc::vec::Vec;
use core::mem::{needs_drop, size_of};

use super::*;
use crate::{ChunkType, Reader, crc32, encode_chunks};

const EMPTY: [u8; 8] = [0x01, 0x00, 0x00, 0x00, 0x79, 0xb8, 0xf8, 0x99];
const TEXT: [u8; 18] = [
    0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x6b, 0x76, 0x20, 0x0a,
    0xe0, 0xcc,
];
const BYTES: [u8; 19] = [
    0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x62, 0x00, 0xff, 0xe3,
    0x2b, 0x85, 0x94,
];
const EXTENSION: [u8; 21] = [
    0x01, 0x00, 0x01, 0x00, 0x01, 0x00, 0x80, 0xa5, 0x04, 0x00, 0x00, 0x00, 0x78, 0xde, 0xad, 0xbe,
    0xef, 0xdd, 0x4a, 0x22, 0xdb,
];

#[derive(Clone, Copy)]
struct RawEntry<'a> {
    key: &'a [u8],
    kind: u8,
    flags: u8,
    value: &'a [u8],
}

fn payload(entries: &[RawEntry<'_>]) -> Vec<u8> {
    let count = u16::try_from(entries.len()).unwrap();
    let mut covered = Vec::new();
    covered.extend_from_slice(&[1, 0]);
    covered.extend_from_slice(&count.to_le_bytes());
    for entry in entries {
        covered.extend_from_slice(&u16::try_from(entry.key.len()).unwrap().to_le_bytes());
        covered.extend_from_slice(&[entry.kind, entry.flags]);
        covered.extend_from_slice(&u32::try_from(entry.value.len()).unwrap().to_le_bytes());
        covered.extend_from_slice(entry.key);
        covered.extend_from_slice(entry.value);
    }
    seal(covered)
}

fn seal(mut covered: Vec<u8>) -> Vec<u8> {
    covered.extend_from_slice(&crc32(&covered).to_le_bytes());
    covered
}

fn text<'a>(key: &'a [u8], value: &'a [u8]) -> RawEntry<'a> {
    RawEntry {
        key,
        kind: 0,
        flags: 0,
        value,
    }
}

fn bytes<'a>(key: &'a [u8], value: &'a [u8]) -> RawEntry<'a> {
    RawEntry {
        key,
        kind: 1,
        flags: 0,
        value,
    }
}

fn assert_borrowed_from(payload: &[u8], bytes: &[u8]) {
    let payload_start = payload.as_ptr() as usize;
    let payload_end = payload_start + payload.len();
    let borrowed_start = bytes.as_ptr() as usize;
    let borrowed_end = borrowed_start + bytes.len();
    assert!(payload_start <= borrowed_start);
    assert!(borrowed_end <= payload_end);
}

#[test]
fn independent_literals_cover_empty_text_bytes_and_extensions() {
    let zero = PayloadLimits::EMBEDDED
        .with_max_meta_entries(0)
        .with_max_meta_bytes(0)
        .with_max_decoded_bytes(0);
    let empty = MetaView::open(&EMPTY, &zero).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.meta_bytes, 0);

    let text = MetaView::open(&TEXT, &PayloadLimits::HOST).unwrap();
    assert_eq!(
        text.entries().next(),
        Some(MetaEntryRef {
            key: "k",
            value: MetaValueRef::Text("v"),
        })
    );
    assert_eq!(text.meta_bytes, 2);

    let bytes = MetaView::open(&BYTES, &PayloadLimits::HOST).unwrap();
    assert_eq!(
        bytes.entries().next(),
        Some(MetaEntryRef {
            key: "b",
            value: MetaValueRef::Bytes(&[0x00, 0xff]),
        })
    );

    let extension = MetaView::open(&EXTENSION, &PayloadLimits::HOST).unwrap();
    assert_eq!(
        extension.entries().next(),
        Some(MetaEntryRef {
            key: "x",
            value: MetaValueRef::Extension {
                kind: 0x80,
                flags: 0xa5,
                bytes: &[0xde, 0xad, 0xbe, 0xef],
            },
        })
    );
}

#[test]
fn values_borrow_the_payload_and_all_noncanonical_pairs_are_extensions() {
    let payload = payload(&[
        text(b"name", b"dashboard"),
        bytes(b"blob", &[0x00, 0xff]),
        RawEntry {
            key: b"reserved",
            kind: 0x02,
            flags: 0,
            value: &[0xff],
        },
        RawEntry {
            key: b"flagged-text",
            kind: 0,
            flags: 1,
            value: &[0xff],
        },
        RawEntry {
            key: b"flagged-bytes",
            kind: 1,
            flags: 0x80,
            value: &[0xfe],
        },
    ]);
    let view = MetaView::open(&payload, &PayloadLimits::HOST).unwrap();
    let entries: Vec<_> = view.entries().collect();
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0].value, MetaValueRef::Text("dashboard"));
    assert_eq!(entries[1].value, MetaValueRef::Bytes(&[0x00, 0xff]));
    assert_eq!(
        entries[2].value,
        MetaValueRef::Extension {
            kind: 0x02,
            flags: 0,
            bytes: &[0xff],
        }
    );
    assert_eq!(
        entries[3].value,
        MetaValueRef::Extension {
            kind: 0,
            flags: 1,
            bytes: &[0xff],
        }
    );
    assert_eq!(
        entries[4].value,
        MetaValueRef::Extension {
            kind: 1,
            flags: 0x80,
            bytes: &[0xfe],
        }
    );

    for entry in entries {
        assert_borrowed_from(&payload, entry.key.as_bytes());
        let value = match entry.value {
            MetaValueRef::Text(value) => value.as_bytes(),
            MetaValueRef::Bytes(value) | MetaValueRef::Extension { bytes: value, .. } => value,
        };
        assert_borrowed_from(&payload, value);
    }
}

#[test]
fn duplicate_queries_preserve_wire_order_and_match_exactly() {
    let payload = payload(&[
        text(b"tag", b"first"),
        text(b"Tag", b"case"),
        bytes(b"tag", b"second"),
        text(b"tag", b"last"),
        text("é".as_bytes(), b"composed"),
        text("e\u{301}".as_bytes(), b"decomposed"),
    ]);
    let view = MetaView::open(&payload, &PayloadLimits::HOST).unwrap();

    assert_eq!(
        view.get_first("tag").unwrap().value,
        MetaValueRef::Text("first")
    );
    assert_eq!(
        view.get_last("tag").unwrap().value,
        MetaValueRef::Text("last")
    );
    assert_eq!(
        view.get_first("Tag").unwrap().value,
        MetaValueRef::Text("case")
    );
    assert_eq!(view.get_first("TAG"), None);
    assert_eq!(
        view.get_first("é").unwrap().value,
        MetaValueRef::Text("composed")
    );
    assert_eq!(
        view.get_first("e\u{301}").unwrap().value,
        MetaValueRef::Text("decomposed")
    );
    assert_eq!(
        view.get_all("tag")
            .map(|entry| entry.value)
            .collect::<Vec<_>>(),
        [
            MetaValueRef::Text("first"),
            MetaValueRef::Bytes(b"second"),
            MetaValueRef::Text("last"),
        ]
    );
}

#[test]
fn entry_iterator_is_cloneable_exact_sized_fused_and_compact() {
    fn assert_exact<I: ExactSizeIterator>(_iter: &I) {}
    fn assert_fused<I: FusedIterator>(_iter: &I) {}

    let payload = payload(&[text(b"a", b"1"), text(b"b", b"2")]);
    let view = MetaView::open(&payload, &PayloadLimits::HOST).unwrap();
    let mut first = view.entries();
    let mut clone = first.clone();
    assert_exact(&first);
    assert_fused(&first);
    assert_eq!(first.len(), 2);
    assert_eq!(first.size_hint(), (2, Some(2)));
    assert_eq!(first.next().unwrap().key, "a");
    assert_eq!(first.len(), 1);
    assert_eq!(clone.nth(1).unwrap().key, "b");
    assert_eq!(clone.len(), 0);
    assert_eq!(clone.next(), None);
    assert_eq!(clone.next(), None);
    assert_eq!(view.into_iter().count(), 2);

    assert!(!needs_drop::<MetaView<'_>>());
    assert!(size_of::<MetaView<'_>>() <= 32);
    assert!(!needs_drop::<MetaEntryIter<'_>>());
    assert!(size_of::<MetaEntryIter<'_>>() <= 24);
}

#[test]
fn version_flags_exact_end_and_crc_have_stable_priority() {
    assert_eq!(
        MetaView::open(&[], &PayloadLimits::HOST),
        Err(MetaDecodeError::Truncated {
            needed: 1,
            available: 0,
        })
    );
    assert_eq!(
        MetaView::open(&[2], &PayloadLimits::HOST),
        Err(MetaDecodeError::UnsupportedVersion(2))
    );
    assert_eq!(
        MetaView::open(&[1], &PayloadLimits::HOST),
        Err(MetaDecodeError::Truncated {
            needed: 8,
            available: 1,
        })
    );

    let flags = seal(alloc::vec![1, 0xa5, 0xff, 0xff]);
    assert_eq!(
        MetaView::open(&flags, &PayloadLimits::HOST),
        Err(MetaDecodeError::UnknownFlags(0xa5))
    );

    let mut trailing_covered = EMPTY[..HEADER_LEN].to_vec();
    trailing_covered.push(0xaa);
    let trailing = seal(trailing_covered);
    assert_eq!(
        MetaView::open(&trailing, &PayloadLimits::HOST),
        Err(MetaDecodeError::PayloadLengthMismatch {
            expected: EMPTY.len(),
            actual: EMPTY.len() + 1,
        })
    );

    let mut bad_crc = EMPTY;
    bad_crc[7] ^= 0x80;
    assert!(matches!(
        MetaView::open(&bad_crc, &PayloadLimits::HOST),
        Err(MetaDecodeError::CrcMismatch { .. })
    ));
}

#[test]
fn declared_count_lower_bound_precedes_the_entry_limit() {
    let one_without_entry = seal(alloc::vec![1, 0, 1, 0]);
    let zero_limit = PayloadLimits::HOST.with_max_meta_entries(0);
    assert_eq!(
        MetaView::open(&one_without_entry, &zero_limit),
        Err(MetaDecodeError::Truncated {
            needed: 16,
            available: 8,
        })
    );

    let maximum_without_entries = seal(alloc::vec![1, 0, 0xff, 0xff]);
    assert_eq!(
        MetaView::open(&maximum_without_entries, &zero_limit),
        Err(MetaDecodeError::Truncated {
            needed: 524_288,
            available: 8,
        })
    );

    let two = payload(&[text(b"a", b""), text(b"b", b"")]);
    assert_eq!(
        MetaView::open(&two, &PayloadLimits::HOST.with_max_meta_entries(1)),
        Err(MetaDecodeError::TooManyEntries { count: 2, limit: 1 })
    );
}

#[test]
fn entry_ranges_check_the_outer_wire_size_before_physical_bounds() {
    fn declared_value_payload(value_len: u32) -> Vec<u8> {
        let mut covered = alloc::vec![1, 0, 1, 0, 1, 0, 1, 0];
        covered.extend_from_slice(&value_len.to_le_bytes());
        covered.push(b'k');
        seal(covered)
    }

    let missing_value = declared_value_payload(1);
    assert_eq!(
        MetaView::open(&missing_value, &PayloadLimits::HOST),
        Err(MetaDecodeError::EntryOutOfBounds {
            index: 0,
            declared_end: 14,
            available: 13,
        })
    );

    let largest_wire_value = declared_value_payload(0xffff_ffee);
    assert_eq!(
        MetaView::open(&largest_wire_value, &PayloadLimits::HOST),
        Err(MetaDecodeError::EntryOutOfBounds {
            index: 0,
            declared_end: u64::from(u32::MAX) - 4,
            available: 13,
        })
    );
    assert_eq!(
        MetaView::open(&declared_value_payload(0xffff_ffef), &PayloadLimits::HOST),
        Err(MetaDecodeError::SizeOverflow)
    );
}

#[test]
fn keys_and_known_text_enforce_their_string_contracts() {
    assert_eq!(
        MetaView::open(&payload(&[text(b"", b"value")]), &PayloadLimits::HOST,),
        Err(MetaDecodeError::EmptyKey { index: 0 })
    );
    assert_eq!(
        MetaView::open(&payload(&[text(&[0xff], b"value")]), &PayloadLimits::HOST,),
        Err(MetaDecodeError::InvalidKeyUtf8 { index: 0 })
    );
    assert_eq!(
        MetaView::open(
            &payload(&[text(b"bad\0key", b"value")]),
            &PayloadLimits::HOST,
        ),
        Err(MetaDecodeError::KeyContainsNul { index: 0 })
    );
    assert_eq!(
        MetaView::open(&payload(&[text(b"key", &[0xff])]), &PayloadLimits::HOST,),
        Err(MetaDecodeError::InvalidTextUtf8 { index: 0 })
    );

    let text_nul = payload(&[text(b"key", b"a\0b")]);
    assert_eq!(
        MetaView::open(&text_nul, &PayloadLimits::HOST)
            .unwrap()
            .get_first("key")
            .unwrap()
            .value,
        MetaValueRef::Text("a\0b")
    );
}

#[test]
fn aggregate_meta_bytes_include_every_key_and_value_but_not_headers() {
    let aggregate_payload = payload(&[
        text(b"a", b"12"),
        RawEntry {
            key: b"bc",
            kind: 0x80,
            flags: 1,
            value: b"345",
        },
    ]);
    let exact = PayloadLimits::HOST
        .with_max_meta_entries(2)
        .with_max_meta_bytes(8)
        .with_max_decoded_bytes(0);
    let view = MetaView::open(&aggregate_payload, &exact).unwrap();
    assert_eq!(view.meta_bytes, 8);
    assert_eq!(
        MetaView::open(&aggregate_payload, &exact.with_max_meta_bytes(7)),
        Err(MetaDecodeError::MetaBytesLimitExceeded {
            needed: 8,
            limit: 7,
        })
    );

    let invalid_key = payload(&[text(&[0xff], b"v")]);
    assert_eq!(
        MetaView::open(&invalid_key, &PayloadLimits::HOST.with_max_meta_bytes(1),),
        Err(MetaDecodeError::MetaBytesLimitExceeded {
            needed: 2,
            limit: 1,
        })
    );
}

#[test]
fn chunk_accessor_is_type_gated_and_retains_source_pointers() {
    let bytes = encode_chunks(&[
        (crate::header::chunk_type::META, 0, TEXT.as_slice()),
        (crate::header::chunk_type::FONT, 0, b"opaque"),
    ]);
    let reader = Reader::open(&bytes).unwrap();
    let mut chunks = reader.chunks();
    let meta_chunk = chunks.next().unwrap();
    let view = meta_chunk.meta(&PayloadLimits::HOST).unwrap().unwrap();
    let entry = view.entries().next().unwrap();
    assert_eq!(meta_chunk.chunk_type(), ChunkType::META);
    assert_borrowed_from(meta_chunk.payload(), entry.key.as_bytes());
    assert_borrowed_from(
        meta_chunk.payload(),
        match entry.value {
            MetaValueRef::Text(value) => value.as_bytes(),
            _ => unreachable!(),
        },
    );

    let font_chunk = chunks.next().unwrap();
    assert_eq!(font_chunk.meta(&PayloadLimits::HOST), Ok(None));
}
