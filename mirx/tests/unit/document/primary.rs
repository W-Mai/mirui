use alloc::vec::Vec;

use super::super::{
    Origin, PayloadInput, PayloadStorage, RawChunkInput, RawChunkPolicy, RelocationAssumption,
    RewriteCapability, TrailingState,
};
use super::*;
use crate::document::{CriticalAssumption, ReservedBitsPolicy};
use crate::{ChunkFlags, FlatImageInput, crc32, encode_chunks, encode_flat};

const TYPE_A: ChunkType = match ChunkType::new(0xa001) {
    Some(chunk_type) => chunk_type,
    None => panic!("nonzero chunk type"),
};
const TYPE_B: ChunkType = match ChunkType::new(0xb001) {
    Some(chunk_type) => chunk_type,
    None => panic!("nonzero chunk type"),
};
const TYPE_C: ChunkType = match ChunkType::new(0xc001) {
    Some(chunk_type) => chunk_type,
    None => panic!("nonzero chunk type"),
};
const TYPE_D: ChunkType = match ChunkType::new(0xd001) {
    Some(chunk_type) => chunk_type,
    None => panic!("nonzero chunk type"),
};
const EXPLICIT_HINTS: PrimaryHints =
    PrimaryHints::new(crate::image::SampleLayout::new(0xa5), 13, 21, 55);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NodeSnapshot {
    id: ChunkId,
    chunk_type: ChunkType,
    flags: ChunkFlags,
    capability: RewriteCapability,
    storage_kind: u8,
    payload_pointer: usize,
    payload_len: usize,
    owned_capacity: Option<usize>,
}

#[derive(Debug, Eq, PartialEq)]
struct DocumentSnapshot {
    logical_len: usize,
    trailing: TrailingState,
    dirty: bool,
    next_id: u32,
    primary: Option<ChunkId>,
    primary_hints: PrimaryHintState,
    origin_kind: u8,
    origin_pointer: usize,
    origin_len: usize,
    origin_capacity: Option<usize>,
    vector_pointer: usize,
    vector_capacity: usize,
    nodes: Vec<NodeSnapshot>,
}

const fn explicit_policy() -> RawChunkPolicy {
    RawChunkPolicy {
        relocation: RelocationAssumption::AssumeRelocatable,
        critical_semantics: CriticalAssumption::AssumeCriticalUnderstood,
        reserved_flag_bits: ReservedBitsPolicy::Reject,
    }
}

fn raw(
    chunk_type: ChunkType,
    payload: &'static [u8],
    policy: RawChunkPolicy,
) -> RawChunkInput<'static> {
    RawChunkInput {
        chunk_type,
        flags: ChunkFlags::NONE,
        payload: PayloadInput::Borrowed(payload),
        policy,
    }
}

fn set_wire_primary(source: &mut [u8], chunk_type: ChunkType) {
    source[20..22].copy_from_slice(&chunk_type.raw().to_le_bytes());
    let checksum = crc32(&source[..40]);
    source[40..44].copy_from_slice(&checksum.to_le_bytes());
}

fn clear_wire_primary(source: &mut [u8]) {
    source[20..22].copy_from_slice(&0u16.to_le_bytes());
    let checksum = crc32(&source[..40]);
    source[40..44].copy_from_slice(&checksum.to_le_bytes());
}

fn id(index: u32) -> ChunkId {
    ChunkId::new(index)
}

fn ids(document: &Document<'_>) -> Vec<ChunkId> {
    document.chunks().map(|chunk| chunk.id()).collect()
}

fn types(document: &Document<'_>) -> Vec<ChunkType> {
    document.chunks().map(|chunk| chunk.chunk_type()).collect()
}

fn snapshot(document: &Document<'_>) -> DocumentSnapshot {
    let (origin_kind, origin_pointer, origin_len, origin_capacity) = match &document.origin {
        Origin::New => (0, 0, 0, None),
        Origin::Borrowed(bytes) => (1, bytes.as_ptr() as usize, bytes.len(), None),
        Origin::Owned(bytes) => (
            2,
            bytes.as_ptr() as usize,
            bytes.len(),
            Some(bytes.capacity()),
        ),
    };
    let (primary, primary_hints, vector_pointer, vector_capacity, nodes) = match &document.state {
        DocumentState::Chunk(chunks) => {
            let nodes = chunks
                .chunks
                .iter()
                .map(|node| {
                    let (storage_kind, payload, owned_capacity) = match &node.payload {
                        PayloadStorage::SourceRange(range) => (
                            0,
                            document
                                .origin
                                .resolve(*range)
                                .expect("validated source range"),
                            None,
                        ),
                        PayloadStorage::Borrowed(bytes) => (1, *bytes, None),
                        PayloadStorage::Owned(bytes) => {
                            (2, bytes.as_slice(), Some(bytes.capacity()))
                        }
                        PayloadStorage::PromotedFlat => (3, &[] as &[u8], None),
                    };
                    NodeSnapshot {
                        id: node.id,
                        chunk_type: node.chunk_type,
                        flags: node.flags,
                        capability: node.capability,
                        storage_kind,
                        payload_pointer: payload.as_ptr() as usize,
                        payload_len: payload.len(),
                        owned_capacity,
                    }
                })
                .collect();
            (
                chunks.primary,
                chunks.primary_hints,
                chunks.chunks.as_ptr() as usize,
                chunks.chunks.capacity(),
                nodes,
            )
        }
        DocumentState::Flat(_) => (None, PrimaryHintState::Missing, 0, 0, Vec::new()),
    };
    DocumentSnapshot {
        logical_len: document.logical_len,
        trailing: document.trailing,
        dirty: document.dirty,
        next_id: document.next_id,
        primary,
        primary_hints,
        origin_kind,
        origin_pointer,
        origin_len,
        origin_capacity,
        vector_pointer,
        vector_capacity,
        nodes,
    }
}

fn nodes_by_id(snapshot: &DocumentSnapshot) -> Vec<NodeSnapshot> {
    let mut nodes = snapshot.nodes.clone();
    nodes.sort_by_key(|node| node.id);
    nodes
}

fn assert_only_order_primary_and_dirty_changed(
    before: &DocumentSnapshot,
    after: &DocumentSnapshot,
) {
    assert_eq!(after.logical_len, before.logical_len);
    assert_eq!(after.trailing, before.trailing);
    assert_eq!(after.next_id, before.next_id);
    assert_eq!(after.origin_kind, before.origin_kind);
    assert_eq!(after.origin_pointer, before.origin_pointer);
    assert_eq!(after.origin_len, before.origin_len);
    assert_eq!(after.origin_capacity, before.origin_capacity);
    assert_eq!(after.vector_pointer, before.vector_pointer);
    assert_eq!(after.vector_capacity, before.vector_capacity);
    assert_eq!(nodes_by_id(after), nodes_by_id(before));
}

#[test]
fn set_primary_rotates_a_duplicate_without_reallocating_and_clear_is_exact() {
    let source = encode_chunks(&[
        (TYPE_A.raw(), 0, b"a0"),
        (TYPE_B.raw(), 0, b"b"),
        (TYPE_A.raw(), 0, b"a1"),
        (TYPE_C.raw(), 0, b"c"),
        (TYPE_A.raw(), 0, b"a2"),
    ]);
    let mut document = Document::open(&source).unwrap();
    let before = snapshot(&document);

    document
        .set_primary_with_hints(id(4), EXPLICIT_HINTS)
        .unwrap();
    let selected = snapshot(&document);
    assert_eq!(document.primary(), Some(id(4)));
    assert_eq!(ids(&document), [id(4), id(0), id(1), id(2), id(3)]);
    assert!(document.is_dirty());
    assert_only_order_primary_and_dirty_changed(&before, &selected);

    document.dirty = false;
    let before_noop = snapshot(&document);
    document
        .set_primary_with_hints(id(4), EXPLICIT_HINTS)
        .unwrap();
    assert_eq!(snapshot(&document), before_noop);

    document.clear_primary().unwrap();
    assert_eq!(document.primary(), None);
    assert_eq!(ids(&document), [id(4), id(0), id(1), id(2), id(3)]);
    assert!(document.is_dirty());
    let cleared = snapshot(&document);
    assert_only_order_primary_and_dirty_changed(&before_noop, &cleared);

    document.dirty = false;
    let before_clear_noop = snapshot(&document);
    document.clear_primary().unwrap();
    assert_eq!(snapshot(&document), before_clear_noop);

    let first_owned = alloc::vec![1, 2, 3];
    let first_pointer = first_owned.as_ptr();
    let first_capacity = first_owned.capacity();
    let selected_owned = alloc::vec![7, 8, 9, 10];
    let selected_pointer = selected_owned.as_ptr();
    let selected_capacity = selected_owned.capacity();
    let mut mixed = Document::new();
    let first = mixed
        .push_raw(RawChunkInput {
            chunk_type: TYPE_A,
            flags: ChunkFlags::NONE,
            payload: PayloadInput::Owned(first_owned),
            policy: explicit_policy(),
        })
        .unwrap();
    mixed
        .push_raw(raw(TYPE_B, b"borrowed", explicit_policy()))
        .unwrap();
    let selected = mixed
        .push_raw(RawChunkInput {
            chunk_type: TYPE_A,
            flags: ChunkFlags::NONE,
            payload: PayloadInput::Owned(selected_owned),
            policy: explicit_policy(),
        })
        .unwrap();
    mixed.dirty = false;
    let before_mixed = snapshot(&mixed);
    mixed
        .set_primary_with_hints(selected, EXPLICIT_HINTS)
        .unwrap();
    let after_mixed = snapshot(&mixed);
    assert_eq!(ids(&mixed), [selected, first, id(1)]);
    assert_only_order_primary_and_dirty_changed(&before_mixed, &after_mixed);
    let by_id = nodes_by_id(&after_mixed);
    assert_eq!(by_id[0].payload_pointer, first_pointer as usize);
    assert_eq!(by_id[0].owned_capacity, Some(first_capacity));
    assert_eq!(by_id[2].payload_pointer, selected_pointer as usize);
    assert_eq!(by_id[2].owned_capacity, Some(selected_capacity));
}

#[test]
fn set_primary_from_none_rotates_a_later_duplicate_of_another_type() {
    let mut source = encode_chunks(&[
        (TYPE_A.raw(), 0, b"a0"),
        (TYPE_B.raw(), 0, b"b0"),
        (TYPE_C.raw(), 0, b"c"),
        (TYPE_A.raw(), 0, b"a1"),
        (TYPE_B.raw(), 0, b"b1"),
    ]);
    clear_wire_primary(&mut source);
    let mut document = Document::open(&source).unwrap();
    let before = snapshot(&document);
    assert_eq!(document.primary(), None);

    document
        .set_primary_with_hints(id(4), EXPLICIT_HINTS)
        .unwrap();
    let after = snapshot(&document);
    assert_eq!(document.primary(), Some(id(4)));
    assert_eq!(ids(&document), [id(0), id(4), id(1), id(2), id(3)]);
    assert_eq!(types(&document), [TYPE_A, TYPE_B, TYPE_B, TYPE_C, TYPE_A]);
    assert_only_order_primary_and_dirty_changed(&before, &after);
}

#[test]
fn primary_selection_validates_layout_and_id_before_changing_state() {
    let flat_source = encode_flat(&FlatImageInput {
        width: 1,
        height: 1,
        stride: 1,
        format: crate::ColorFormat::A8,
        main: &[7],
        extra: None,
    });
    let mut flat = Document::open(&flat_source).unwrap();
    let before_flat = snapshot(&flat);
    assert_eq!(flat.set_primary(id(0)), Err(EditError::ChunkLayoutRequired));
    assert_eq!(snapshot(&flat), before_flat);
    assert_eq!(flat.clear_primary(), Err(EditError::ChunkLayoutRequired));
    assert_eq!(snapshot(&flat), before_flat);

    let mut source = encode_chunks(&[(TYPE_A.raw(), 0, b"a")]);
    clear_wire_primary(&mut source);
    let mut document = Document::open(&source).unwrap();
    let before = snapshot(&document);
    document.clear_primary().unwrap();
    assert_eq!(snapshot(&document), before);
    assert_eq!(document.set_primary(id(99)), Err(EditError::InvalidChunkId));
    assert_eq!(snapshot(&document), before);

    let mut empty = Document::new();
    empty.dirty = false;
    let before_empty = snapshot(&empty);
    empty.clear_primary().unwrap();
    assert_eq!(snapshot(&empty), before_empty);
    assert_eq!(empty.set_primary(id(0)), Err(EditError::InvalidChunkId));
    assert_eq!(snapshot(&empty), before_empty);
}

#[test]
fn documents_without_a_primary_do_not_apply_shadow_restrictions() {
    let mut source = encode_chunks(&[
        (TYPE_A.raw(), 0, b"a0"),
        (TYPE_B.raw(), 0, b"b"),
        (TYPE_A.raw(), 0, b"a1"),
    ]);
    clear_wire_primary(&mut source);
    let mut document = Document::open(&source).unwrap();
    assert_eq!(document.primary(), None);

    let inserted = document
        .insert_raw_before(id(0), raw(TYPE_A, b"new", explicit_policy()))
        .unwrap();
    assert_eq!(ids(&document), [inserted, id(0), id(1), id(2)]);
    assert_eq!(document.primary(), None);

    document.dirty = false;
    document.move_after(inserted, id(2)).unwrap();
    assert_eq!(ids(&document), [id(0), id(1), id(2), inserted]);
    assert!(document.is_dirty());
    assert_eq!(document.primary(), None);

    document.dirty = false;
    document.set_type(id(1), TYPE_A, explicit_policy()).unwrap();
    assert_eq!(types(&document), [TYPE_A, TYPE_A, TYPE_A, TYPE_A]);
    assert!(document.is_dirty());
    assert_eq!(document.primary(), None);
}

#[test]
fn insert_rejects_both_shadowing_positions_before_policy_and_reserve() {
    let mut source = encode_chunks(&[
        (TYPE_B.raw(), 0, b"b"),
        (TYPE_A.raw(), 0, b"primary"),
        (TYPE_C.raw(), 0, b"c"),
        (TYPE_A.raw(), 0, b"duplicate"),
    ]);
    set_wire_primary(&mut source, TYPE_A);
    let mut document = Document::open(&source).unwrap();
    let before = snapshot(&document);

    assert_eq!(
        document.insert_raw_before(id(1), raw(TYPE_A, b"new", RawChunkPolicy::infer())),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.insert_raw_after(id(0), raw(TYPE_A, b"new", RawChunkPolicy::infer())),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);

    document.next_id = u32::MAX;
    let exhausted = snapshot(&document);
    assert_eq!(
        document.insert_raw_before(id(1), raw(TYPE_A, b"new", RawChunkPolicy::infer())),
        Err(EditError::ChunkIdExhausted)
    );
    assert_eq!(snapshot(&document), exhausted);
    document.next_id = before.next_id;

    let inserted = document
        .insert_raw_after(id(1), raw(TYPE_A, b"allowed", explicit_policy()))
        .unwrap();
    assert_eq!(inserted, id(4));
    assert_eq!(document.primary(), Some(id(1)));
    assert_eq!(ids(&document), [id(0), id(1), id(4), id(2), id(3)]);
    assert_eq!(types(&document), [TYPE_B, TYPE_A, TYPE_A, TYPE_C, TYPE_A]);
}

#[test]
fn moves_project_both_directions_and_keep_self_and_adjacent_noops_clean() {
    let mut source = encode_chunks(&[
        (TYPE_B.raw(), 0, b"b"),
        (TYPE_A.raw(), 0, b"primary"),
        (TYPE_C.raw(), 0, b"c"),
        (TYPE_A.raw(), 0, b"duplicate"),
        (TYPE_D.raw(), 0, b"d"),
    ]);
    set_wire_primary(&mut source, TYPE_A);
    let mut document = Document::open(&source).unwrap();
    let before = snapshot(&document);

    assert_eq!(
        document.move_before(id(3), id(1)),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.move_after(id(3), id(0)),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.move_after(id(1), id(3)),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.move_before(id(1), id(4)),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.move_before(id(99), id(1)),
        Err(EditError::InvalidChunkId)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.move_after(id(3), id(99)),
        Err(EditError::InvalidChunkId)
    );
    assert_eq!(snapshot(&document), before);

    document.move_after(id(1), id(2)).unwrap();
    let moved = snapshot(&document);
    assert_eq!(ids(&document), [id(0), id(2), id(1), id(3), id(4)]);
    assert_eq!(document.primary(), Some(id(1)));
    assert!(document.is_dirty());
    assert_only_order_primary_and_dirty_changed(&before, &moved);

    document.dirty = false;
    let before_noops = snapshot(&document);
    document.move_before(id(1), id(3)).unwrap();
    assert_eq!(snapshot(&document), before_noops);
    document.move_after(id(3), id(1)).unwrap();
    assert_eq!(snapshot(&document), before_noops);
    document.move_before(id(1), id(1)).unwrap();
    assert_eq!(snapshot(&document), before_noops);
    document.move_after(id(1), id(1)).unwrap();
    assert_eq!(snapshot(&document), before_noops);
}

#[test]
fn type_changes_project_primary_identity_before_payload_policy() {
    let mut source = encode_chunks(&[
        (TYPE_B.raw(), 0, b"b"),
        (TYPE_A.raw(), 0, b"primary"),
        (TYPE_C.raw(), 0, b"c"),
        (TYPE_D.raw(), 0, b"d"),
    ]);
    set_wire_primary(&mut source, TYPE_A);
    let mut document = Document::open(&source).unwrap();
    let before = snapshot(&document);

    assert_eq!(
        document.set_type(id(0), TYPE_A, RawChunkPolicy::infer()),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(
        document.set_type(id(1), TYPE_B, RawChunkPolicy::infer()),
        Err(EditError::WouldShadowPrimary)
    );
    assert_eq!(snapshot(&document), before);

    document.set_type(id(2), TYPE_A, explicit_policy()).unwrap();
    assert_eq!(types(&document), [TYPE_B, TYPE_A, TYPE_A, TYPE_D]);
    assert_eq!(document.primary(), Some(id(1)));
    assert!(document.is_dirty());
    let changed_duplicate = snapshot(&document);
    assert_eq!(changed_duplicate.vector_pointer, before.vector_pointer);
    assert_eq!(changed_duplicate.vector_capacity, before.vector_capacity);
    assert_eq!(changed_duplicate.next_id, before.next_id);
    assert_eq!(
        changed_duplicate.nodes[2].payload_pointer,
        before.nodes[2].payload_pointer
    );

    document.dirty = false;
    let before_exact = snapshot(&document);
    document
        .set_type(id(1), TYPE_A, RawChunkPolicy::infer())
        .unwrap();
    assert_eq!(snapshot(&document), before_exact);

    document.set_type(id(1), TYPE_D, explicit_policy()).unwrap();
    assert_eq!(types(&document), [TYPE_B, TYPE_D, TYPE_A, TYPE_D]);
    assert_eq!(document.primary(), Some(id(1)));
}
