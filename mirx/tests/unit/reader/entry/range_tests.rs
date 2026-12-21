use super::*;
use crate::{Reader, encode_chunks};

#[test]
fn isolated_records_and_complete_sources_enforce_identical_ranges() {
    let original = encode_chunks(&[(crate::header::chunk_type::META, 0, b"payload")]);
    let file = crate::reader::parse_file_header(&original).unwrap();
    let header = crate::reader::parse_chunk_header(&original, file).unwrap();
    let table = ChunkTableMeta::from_header(header, 1).unwrap();
    let start = table.record_offset(0).unwrap();
    for offset in [0, 43, 44, 59, 60, 61, header.file_size, u32::MAX] {
        for size in [0, 1, 7, u32::MAX] {
            let mut bytes = original.clone();
            bytes[start + 4..start + 8].copy_from_slice(&offset.to_le_bytes());
            bytes[start + 8..start + 12].copy_from_slice(&size.to_le_bytes());
            let bounded = table.validate_record(&bytes[start..start + 16], 0, header.file_size);
            assert_eq!(bounded.err(), Reader::open(&bytes).err());
        }
    }
    let mut record = [0; CHUNK_TABLE_ENTRY_LEN];
    record.copy_from_slice(&original[start..start + CHUNK_TABLE_ENTRY_LEN]);
    record[15] = 1;
    assert_eq!(
        table.validate_record(&record, 0, header.file_size),
        Err(ReadError::ReservedNonZero { offset: start + 15 })
    );
    assert_eq!(
        table.validate_record(&record[..15], 0, header.file_size),
        Err(ReadError::Truncated {
            needed: start + 16,
            available: start + 15,
        })
    );
}

#[test]
fn isolated_table_validation_does_not_require_payload_storage() {
    let bytes = encode_chunks(&[(crate::header::chunk_type::META, 0, b"")]);
    let file = crate::reader::parse_file_header(&bytes).unwrap();
    let mut header = crate::reader::parse_chunk_header(&bytes, file).unwrap();
    header.file_size = u32::MAX;
    let table = ChunkTableMeta::from_header(header, 1).unwrap();
    let mut record = [0; CHUNK_TABLE_ENTRY_LEN];
    record[..2].copy_from_slice(&crate::header::chunk_type::META.to_le_bytes());
    record[4..8].copy_from_slice(&(u32::MAX - 8).to_le_bytes());
    record[8..12].copy_from_slice(&8u32.to_le_bytes());
    assert_eq!(
        table
            .validate_record(&record, 0, header.file_size)
            .unwrap()
            .payload_size,
        8
    );
    assert!(table.record_offset(1).is_err());
    assert!(table.record_offset(usize::MAX).is_err());
    assert_eq!(
        core::mem::size_of::<ChunkTableMeta>(),
        2 * core::mem::size_of::<usize>()
    );
}
