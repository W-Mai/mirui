use alloc::vec;

use super::*;
use crate::header::{CHUNK_FILE_HEADER_LEN, chunk_type};
use crate::{ReadOptions, Reader, crc32, encode_chunks};

#[test]
fn iterates_source_bound_records_in_both_directions() {
    let bytes = encode_chunks(&[(0xbeef, 0xa500, b"abc"), (chunk_type::IMAGE, 0, b"xy")]);
    let reader = Reader::open(&bytes).unwrap();
    let mut entries = reader.chunks();
    assert_eq!(entries.len(), 2);

    let first = entries.next().unwrap();
    assert_eq!(first.index(), 0);
    assert_eq!(first.chunk_type().raw(), 0xbeef);
    assert_eq!(first.flags().bits(), 0xa500);
    assert_eq!(first.payload(), b"abc");
    assert_eq!(
        first.payload().as_ptr(),
        bytes[first.payload_offset() as usize..].as_ptr()
    );

    let mut clone = entries.clone();
    assert_eq!(clone.next().unwrap().index(), 1);
    assert_eq!(clone.next(), None);
    assert_eq!(entries.len(), 1);

    let last = entries.next_back().unwrap();
    assert_eq!(last.index(), 1);
    assert_eq!(last.chunk_type(), ChunkType::IMAGE);
    assert_eq!(last.payload(), b"xy");
    assert_eq!(entries.len(), 0);
    assert_eq!(entries.next(), None);
    assert_eq!(entries.next_back(), None);
}

#[test]
fn rejects_table_bounds_type_zero_and_reserved_bytes_during_open() {
    let valid = encode_chunks(&[(chunk_type::META, 0, b"a"), (chunk_type::FONT, 0, b"b")]);
    let table_end = CHUNK_FILE_HEADER_LEN + 2 * CHUNK_TABLE_ENTRY_LEN;
    let mut truncated_table = valid[..table_end - 1].to_vec();
    let truncated_len = truncated_table.len() as u32;
    truncated_table[16..20].copy_from_slice(&truncated_len.to_le_bytes());
    let checksum = crc32(&truncated_table[..40]);
    truncated_table[40..44].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(
        Reader::open(&truncated_table),
        Err(ReadError::ChunkTableOutOfBounds {
            offset: CHUNK_FILE_HEADER_LEN as u32,
            count: 2,
            file_size: table_end as u32 - 1,
        })
    );

    let mut before_header = encode_chunks(&[]);
    before_header[12..16].copy_from_slice(&8u32.to_le_bytes());
    let checksum = crc32(&before_header[..40]);
    before_header[40..44].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(
        Reader::open(&before_header),
        Err(ReadError::ChunkTableBeforeHeader { offset: 8 })
    );

    let mut type_zero = valid.clone();
    type_zero[CHUNK_FILE_HEADER_LEN..CHUNK_FILE_HEADER_LEN + 2]
        .copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(Reader::open(&type_zero), Err(ReadError::InvalidChunkType));

    for relative in 12..16 {
        let mut reserved = valid.clone();
        let bad_offset = CHUNK_FILE_HEADER_LEN + CHUNK_TABLE_ENTRY_LEN + relative;
        reserved[bad_offset] = 1;
        assert_eq!(
            Reader::open(&reserved),
            Err(ReadError::ReservedNonZero { offset: bad_offset })
        );
    }
}

#[test]
fn rejects_every_bad_payload_before_iteration() {
    let mut bytes = encode_chunks(&[(chunk_type::META, 0, b"ok"), (chunk_type::FONT, 0, b"bad")]);
    let second = CHUNK_FILE_HEADER_LEN + CHUNK_TABLE_ENTRY_LEN;
    let offset = bytes.len() as u32 - 1;
    let size = 2u32;
    bytes[second + 4..second + 8].copy_from_slice(&offset.to_le_bytes());
    bytes[second + 8..second + 12].copy_from_slice(&size.to_le_bytes());
    assert_eq!(
        Reader::open(&bytes),
        Err(ReadError::ChunkPayloadOutOfBounds {
            index: 1,
            offset,
            size,
        })
    );

    let mut overflow = encode_chunks(&[(chunk_type::META, 0, b"")]);
    overflow[CHUNK_FILE_HEADER_LEN + 4..CHUNK_FILE_HEADER_LEN + 8]
        .copy_from_slice(&u32::MAX.to_le_bytes());
    overflow[CHUNK_FILE_HEADER_LEN + 8..CHUNK_FILE_HEADER_LEN + 12]
        .copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        Reader::open(&overflow),
        Err(ReadError::ChunkPayloadOutOfBounds { index: 0, .. })
    ));

    let mut bad_start = encode_chunks(&[(chunk_type::META, 0, b"")]);
    let offset = bad_start.len() as u32 + 1;
    bad_start[CHUNK_FILE_HEADER_LEN + 4..CHUNK_FILE_HEADER_LEN + 8]
        .copy_from_slice(&offset.to_le_bytes());
    assert_eq!(
        Reader::open(&bad_start),
        Err(ReadError::ChunkPayloadOutOfBounds {
            index: 0,
            offset,
            size: 0,
        })
    );
}

#[test]
fn honors_chunk_limits() {
    let bytes = encode_chunks(&[(chunk_type::META, 0, b"a"), (chunk_type::FONT, 0, b"b")]);
    let options = ReadOptions::new().with_max_chunks(1);
    assert_eq!(
        Reader::open_with(&bytes, &options),
        Err(ReadError::TooManyChunks { count: 2, limit: 1 })
    );

    let over_default = usize::from(ReadOptions::DEFAULT_MAX_CHUNKS) + 1;
    let chunks = vec![(chunk_type::META, 0, b"" as &[u8]); over_default];
    let bytes = encode_chunks(&chunks);
    assert_eq!(
        Reader::open(&bytes),
        Err(ReadError::TooManyChunks {
            count: over_default as u16,
            limit: ReadOptions::DEFAULT_MAX_CHUNKS,
        })
    );
    let options = ReadOptions::new().with_max_chunks(over_default as u16);
    assert_eq!(options.max_chunks(), over_default as u16);
    assert_eq!(
        Reader::open_with(&bytes, &options).unwrap().chunks().len(),
        over_default
    );
}

#[test]
fn empty_payloads_and_duplicate_types_are_preserved() {
    let bytes = encode_chunks(&[(chunk_type::META, 0, b""), (chunk_type::META, 0x8000, b"x")]);
    let reader = Reader::open(&bytes).unwrap();
    let mut entries = reader.chunks();
    assert_eq!(entries.next().unwrap().payload(), b"");
    assert_eq!(entries.next().unwrap().flags().bits(), 0x8000);
}

#[test]
fn accepts_primary_type_zero_and_payloads_ending_at_eof() {
    let mut bytes = encode_chunks(&[(chunk_type::META, 0, b"tail"), (chunk_type::FONT, 0, b"")]);
    bytes[20..22].copy_from_slice(&0u16.to_le_bytes());
    let checksum = crc32(&bytes[..40]);
    bytes[40..44].copy_from_slice(&checksum.to_le_bytes());

    let reader = Reader::open(&bytes).unwrap();
    let entries = reader.chunks().collect::<alloc::vec::Vec<_>>();
    assert_eq!(entries[0].payload(), b"tail");
    assert_eq!(entries[1].payload(), b"");
    assert_eq!(entries[1].payload_offset() as usize, bytes.len());
}

#[test]
fn flat_sources_have_an_empty_chunk_iterator() {
    let mut bytes = vec![0; crate::FLAT_HEADER_LEN + 1];
    bytes[..4].copy_from_slice(b"MIRX");
    bytes[4] = crate::VERSION_MAJOR;
    bytes[5] = crate::VERSION_MINOR;
    bytes[6] = crate::Layout::Flat.to_u8();
    bytes[8] = crate::ColorFormat::A8.to_u8();
    bytes[12..16].copy_from_slice(&1u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
    let checksum = crc32(&bytes[..24]);
    bytes[24..28].copy_from_slice(&checksum.to_le_bytes());
    let reader = Reader::open(&bytes).unwrap();
    assert_eq!(reader.chunks().len(), 0);
}
