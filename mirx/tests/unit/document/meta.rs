use alloc::{borrow::Cow, vec, vec::Vec};
use core::mem::size_of;

use super::*;
use crate::document::{
    CriticalAssumption, EncodeOptions, OpenOptions, PayloadInput, PayloadOrigin, RawChunkInput,
    RawChunkPolicy, RelocationAssumption, ReservedBitsPolicy,
};
use crate::extension::SourcePolicy;
use crate::meta::{MetaEntry, MetaValue, MetaValueRef};
use crate::{ColorFormat, FlatImageAsset, PayloadLimits, crc32, encode_chunks};

fn id(counter: u32) -> ChunkId {
    ChunkId::new(counter)
}

fn sample_meta() -> Meta {
    Meta::from_entries(vec![
        MetaEntry::text("tag", "first"),
        MetaEntry::bytes("tag", vec![0x00, 0xff]),
        MetaEntry::extension("vendor", 0x80, 0xa5, vec![1, 2, 3]),
    ])
}

fn decoded_bytes(meta: &Meta) -> usize {
    meta.entries.len() * size_of::<MetaEntry>()
        + meta
            .entries
            .iter()
            .map(|entry| {
                entry.key.len()
                    + match &entry.value {
                        MetaValue::Text(value) => value.len(),
                        MetaValue::Bytes(value) | MetaValue::Extension { bytes: value, .. } => {
                            value.len()
                        }
                    }
            })
            .sum::<usize>()
}

fn meta_file(payload: &[u8], flags: ChunkFlags) -> Vec<u8> {
    encode_chunks(&[(ChunkType::META.raw(), flags.bits(), payload)])
}

fn explicit_policy() -> RawChunkPolicy {
    RawChunkPolicy {
        relocation: RelocationAssumption::AssumeRelocatable,
        critical_semantics: CriticalAssumption::AssumeCriticalUnderstood,
        reserved_flag_bits: ReservedBitsPolicy::Reject,
    }
}

#[test]
fn typed_push_query_and_reopen_preserve_order_duplicates_and_extensions() {
    let expected = sample_meta();
    let mut document = Document::new();
    let meta_id = document
        .push_meta_with_flags(&expected, ChunkFlags::CRITICAL)
        .unwrap();

    assert_eq!(meta_id, id(0));
    assert_eq!(
        document.get(meta_id).unwrap().payload_origin(),
        PayloadOrigin::OWNED
    );
    assert_eq!(
        document
            .get(meta_id)
            .unwrap()
            .meta()
            .unwrap()
            .get_all("tag")
            .map(|entry| entry.value)
            .collect::<Vec<_>>(),
        [
            MetaValueRef::Text("first"),
            MetaValueRef::Bytes(&[0x00, 0xff]),
        ]
    );

    let encoded = document.encode(&EncodeOptions::new()).unwrap();
    let reopened = Document::open(&encoded).unwrap();
    let reopened_id = reopened.chunks().next().unwrap().id();
    let view = reopened.meta_at(reopened_id).unwrap();
    assert_eq!(view.len(), 3);
    assert_eq!(
        view.get_last("vendor").unwrap().value,
        MetaValueRef::Extension {
            kind: 0x80,
            flags: 0xa5,
            bytes: &[1, 2, 3],
        }
    );
}

#[test]
fn exact_replacement_is_a_storage_noop_and_changed_replacement_keeps_identity() {
    let expected = sample_meta();
    let payload = expected.encode().unwrap();
    let source = meta_file(&payload, ChunkFlags::NONE);
    let mut document = Document::open(&source).unwrap();
    let meta_id = document.chunks().next().unwrap().id();
    let pointer = document
        .get(meta_id)
        .unwrap()
        .payload_bytes()
        .unwrap()
        .as_ptr();

    document.replace_meta(meta_id, &expected).unwrap();
    assert!(!document.is_dirty());
    assert_eq!(
        document
            .get(meta_id)
            .unwrap()
            .payload_bytes()
            .unwrap()
            .as_ptr(),
        pointer
    );

    let mut changed = expected.clone();
    changed.entries[0] = MetaEntry::text("tag", "changed");
    document.replace_meta(meta_id, &changed).unwrap();
    assert!(document.is_dirty());
    assert_eq!(document.chunks().next().unwrap().id(), meta_id);
    assert_eq!(
        document.get(meta_id).unwrap().payload_origin(),
        PayloadOrigin::OWNED
    );
    assert_eq!(
        document
            .meta_at(meta_id)
            .unwrap()
            .get_first("tag")
            .unwrap()
            .value,
        MetaValueRef::Text("changed")
    );
}

#[test]
fn edits_commit_only_after_explicit_commit_and_validation() {
    let payload = sample_meta().encode().unwrap();
    let source = meta_file(&payload, ChunkFlags::NONE);
    let mut document = Document::open(&source).unwrap();
    let meta_id = document.chunks().next().unwrap().id();

    let mut edit = document.get_mut(meta_id).unwrap().edit_meta().unwrap();
    edit.insert(1, MetaEntry::text("tag", "middle")).unwrap();
    edit.commit().unwrap();
    assert_eq!(
        document
            .meta_at(meta_id)
            .unwrap()
            .get_all("tag")
            .map(|entry| entry.value)
            .collect::<Vec<_>>(),
        [
            MetaValueRef::Text("first"),
            MetaValueRef::Text("middle"),
            MetaValueRef::Bytes(&[0x00, 0xff]),
        ]
    );

    let before = document.encode(&EncodeOptions::new()).unwrap();
    drop(document.get_mut(meta_id).unwrap().edit_meta().unwrap());
    assert_eq!(document.encode(&EncodeOptions::new()).unwrap(), before);

    let mut edit = document.get_mut(meta_id).unwrap().edit_meta().unwrap();
    edit.entries.push(MetaEntry::text("", "invalid"));
    assert!(matches!(
        edit.commit(),
        Err(EditError::InvalidMeta(MetaEncodeError::InvalidPayload(
            MetaDecodeError::EmptyKey { .. }
        )))
    ));
    assert_eq!(document.encode(&EncodeOptions::new()).unwrap(), before);

    assert!(document.get_mut(id(99)).is_none());
}

#[test]
fn retained_limits_separate_borrowed_reads_from_owned_edits() {
    let expected = sample_meta();
    let payload = expected.encode().unwrap();
    let source = meta_file(&payload, ChunkFlags::NONE);
    let meta_bytes = expected
        .entries
        .iter()
        .map(|entry| {
            entry.key.len()
                + match &entry.value {
                    MetaValue::Text(value) => value.len(),
                    MetaValue::Bytes(value) | MetaValue::Extension { bytes: value, .. } => {
                        value.len()
                    }
                }
        })
        .sum::<usize>();
    let decoded = decoded_bytes(&expected);
    let exact = PayloadLimits::HOST
        .with_max_meta_entries(3)
        .with_max_meta_bytes(meta_bytes)
        .with_max_decoded_bytes(decoded);
    let borrowed_only = exact.with_max_decoded_bytes(0);
    let options = OpenOptions::new().with_payload_limits(&borrowed_only);
    let mut document = Document::open_with(&source, &options).unwrap();
    let meta_id = document.chunks().next().unwrap().id();

    assert_eq!(document.meta_at(meta_id).unwrap().len(), 3);
    assert!(matches!(
        document.get_mut(meta_id).unwrap().edit_meta(),
        Err(EditError::InvalidMeta(MetaEncodeError::InvalidPayload(
            MetaDecodeError::DecodedBytesLimitExceeded {
                needed,
                limit: 0,
            }
        ))) if needed == decoded
    ));

    let mut authored = Document::new_with_limits(&exact.with_max_meta_entries(2));
    assert_eq!(
        authored.push_meta(&expected),
        Err(EditError::InvalidMeta(MetaEncodeError::InvalidPayload(
            MetaDecodeError::TooManyEntries { count: 3, limit: 2 }
        )))
    );
    assert_eq!(authored.chunks().len(), 0);

    let mut authored = Document::new_with_limits(&exact.with_max_meta_bytes(meta_bytes - 1));
    assert!(matches!(
        authored.push_meta(&expected),
        Err(EditError::InvalidMeta(MetaEncodeError::InvalidPayload(
            MetaDecodeError::MetaBytesLimitExceeded { .. }
        )))
    ));
    assert_eq!(authored.chunks().len(), 0);
}

#[test]
fn raw_inference_recognizes_valid_meta_and_keeps_invalid_payloads_explicit() {
    let payload = sample_meta().encode().unwrap();
    let mut document = Document::new();
    let valid_id = document
        .push_raw(RawChunkInput {
            chunk_type: ChunkType::META,
            flags: ChunkFlags::CRITICAL,
            payload: PayloadInput::Borrowed(&payload),
            policy: RawChunkPolicy::infer(),
        })
        .unwrap();
    assert_eq!(document.meta_at(valid_id).unwrap().len(), 3);

    let mut invalid = payload.clone();
    let last = invalid.len() - 1;
    invalid[last] ^= 0x80;
    assert!(matches!(
        document.push_raw(RawChunkInput {
            chunk_type: ChunkType::META,
            flags: ChunkFlags::CRITICAL,
            payload: PayloadInput::Borrowed(&invalid),
            policy: RawChunkPolicy::infer(),
        }),
        Err(EditError::InvalidMeta(MetaEncodeError::InvalidPayload(
            MetaDecodeError::CrcMismatch { .. }
        )))
    ));
    assert_eq!(document.chunks().len(), 1);

    let opaque_id = document
        .push_raw(RawChunkInput {
            chunk_type: ChunkType::META,
            flags: ChunkFlags::CRITICAL,
            payload: PayloadInput::Borrowed(&invalid),
            policy: explicit_policy(),
        })
        .unwrap();
    assert!(matches!(
        document.meta_at(opaque_id),
        Err(ChunkAccessError::InvalidPayload(
            MetaDecodeError::CrcMismatch { .. }
        ))
    ));
}

#[test]
fn access_errors_and_reserved_flag_rewrites_are_explicit() {
    let pixels = [0u8; 1];
    let flat = Document::new_flat(FlatImageAsset::new(
        1,
        1,
        ColorFormat::A8,
        ColorFormat::A8.minimum_stride(1).unwrap(),
        Cow::Borrowed(&pixels),
    ))
    .unwrap();
    assert_eq!(
        flat.meta_at(id(0)),
        Err(ChunkAccessError::ChunkLayoutRequired)
    );

    let expected = sample_meta();
    let payload = expected.encode().unwrap();
    let source = meta_file(&payload, ChunkFlags::from_bits_retain(0x0002));
    let mut document = Document::open(&source).unwrap();
    let meta_id = document.chunks().next().unwrap().id();
    assert_eq!(
        document.meta_at(id(99)),
        Err(ChunkAccessError::InvalidChunkId)
    );

    document.replace_meta(meta_id, &expected).unwrap();
    assert!(!document.is_dirty());
    let mut changed = expected.clone();
    changed.entries.push(MetaEntry::text("new", "value"));
    assert_eq!(
        document.replace_meta(meta_id, &changed),
        Err(EditError::ReservedFlagBits { bits: 0x0002 })
    );
    assert!(!document.is_dirty());

    let policies = [SourcePolicy {
        chunk_type: ChunkType::META,
        policy: RawChunkPolicy {
            relocation: RelocationAssumption::Infer,
            critical_semantics: CriticalAssumption::Infer,
            reserved_flag_bits: ReservedBitsPolicy::Preserve,
        },
    }];
    let options = OpenOptions::new().with_source_policies(&policies);
    let mut preserving = Document::open_with(&source, &options).unwrap();
    let meta_id = preserving.chunks().next().unwrap().id();
    preserving.replace_meta(meta_id, &changed).unwrap();
    assert_eq!(preserving.get(meta_id).unwrap().flags().bits(), 0x0002);
    assert_eq!(preserving.meta_at(meta_id).unwrap().len(), 4);

    let malformed = {
        let mut bytes = payload.clone();
        bytes[1] = 1;
        let covered_len = bytes.len() - 4;
        let checksum = crc32(&bytes[..covered_len]);
        bytes[covered_len..].copy_from_slice(&checksum.to_le_bytes());
        bytes
    };
    let source = meta_file(&malformed, ChunkFlags::NONE);
    let opaque = Document::open(&source).unwrap();
    let meta_id = opaque.chunks().next().unwrap().id();
    assert_eq!(
        opaque.meta_at(meta_id),
        Err(ChunkAccessError::InvalidPayload(
            MetaDecodeError::UnknownFlags(1)
        ))
    );

    let mut wrong_type = Document::new();
    let font_id = wrong_type
        .push_raw(RawChunkInput {
            chunk_type: ChunkType::FONT,
            flags: ChunkFlags::NONE,
            payload: PayloadInput::Borrowed(b"opaque"),
            policy: explicit_policy(),
        })
        .unwrap();
    assert_eq!(
        wrong_type.meta_at(font_id),
        Err(ChunkAccessError::UnexpectedChunkType {
            expected: ChunkType::META,
            actual: ChunkType::FONT,
        })
    );
}
