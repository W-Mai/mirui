use alloc::vec;

use super::*;

const fn understood_policy() -> Policy {
    Policy::infer()
        .with_relocation(Relocation::AssumeRelocatable)
        .with_critical_semantics(Critical::AssumeCriticalUnderstood)
}

#[test]
fn insertion_and_replacement_commit_one_complete_extension() {
    let first = ChunkType::new(0x8001).unwrap();
    let second = ChunkType::new(0x8002).unwrap();
    let mut document = Document::new();
    let id = document
        .push_extension(Extension::borrowed(first, b"old").with_policy(understood_policy()))
        .unwrap();

    document
        .get_mut(id)
        .unwrap()
        .replace_extension(
            Extension::owned(second, vec![1, 2, 3])
                .with_flags(ChunkFlags::CRITICAL)
                .with_policy(understood_policy()),
        )
        .unwrap();

    let chunk = document.get(id).unwrap();
    assert_eq!(chunk.chunk_type(), second);
    assert_eq!(chunk.flags(), ChunkFlags::CRITICAL);
    assert_eq!(chunk.payload_bytes(), Some([1, 2, 3].as_slice()));
}

#[test]
fn rejected_replacement_preserves_the_complete_chunk() {
    let chunk_type = ChunkType::new(0x8001).unwrap();
    let mut document = Document::new();
    let id = document
        .push_extension(Extension::borrowed(chunk_type, b"old").with_policy(understood_policy()))
        .unwrap();

    assert!(
        document
            .get_mut(id)
            .unwrap()
            .replace_extension(Extension::borrowed(ChunkType::IMAGE, b"invalid"))
            .is_err()
    );
    let chunk = document.get(id).unwrap();
    assert_eq!(chunk.chunk_type(), chunk_type);
    assert_eq!(chunk.flags(), ChunkFlags::NONE);
    assert_eq!(chunk.payload_bytes(), Some(b"old".as_slice()));
}
