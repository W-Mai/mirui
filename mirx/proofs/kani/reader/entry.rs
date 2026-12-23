use super::ChunkTableMeta;
use crate::header::{CHUNK_FILE_HEADER_LEN, CHUNK_TABLE_ENTRY_LEN};

#[kani::proof]
fn proof_chunk_table_meta_from_header_unconstrained() {
    let chunk_count: u16 = kani::any();
    let chunk_table_offset: u32 = kani::any();
    let file_size: u32 = kani::any();
    let max_chunks: u16 = kani::any();

    if let Ok(meta) =
        ChunkTableMeta::from_header_parts(chunk_count, chunk_table_offset, file_size, max_chunks)
    {
        assert!(chunk_count <= max_chunks);
        assert!(chunk_table_offset >= CHUNK_FILE_HEADER_LEN as u32);
        let end =
            u64::from(chunk_table_offset) + u64::from(chunk_count) * CHUNK_TABLE_ENTRY_LEN as u64;
        assert!(end <= u64::from(file_size));
        if chunk_count > 0 {
            let idx: usize = kani::any();
            kani::assume(idx < usize::from(chunk_count));
            let rec_off = meta.record_offset_opt(idx).unwrap();
            assert!(rec_off + CHUNK_TABLE_ENTRY_LEN <= file_size as usize);
        }
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_chunk_table_validate_record_untrusted() {
    let file_size: u32 = 128;
    let meta =
        ChunkTableMeta::from_header_parts(2, CHUNK_FILE_HEADER_LEN as u32, file_size, 4).unwrap();

    let record: [u8; CHUNK_TABLE_ENTRY_LEN] = kani::any();
    let rec_len: usize = kani::any();
    kani::assume(rec_len <= CHUNK_TABLE_ENTRY_LEN);
    let index: usize = kani::any();
    kani::assume(index < 2);

    if let Ok(entry) = meta.check_record(&record[..rec_len], index, file_size) {
        assert_eq!(rec_len, CHUNK_TABLE_ENTRY_LEN);
        let end = entry
            .payload_offset
            .checked_add(entry.payload_size)
            .unwrap();
        assert!(end <= file_size);
        let table_end = (CHUNK_FILE_HEADER_LEN + 2 * CHUNK_TABLE_ENTRY_LEN) as u32;
        assert!(entry.payload_offset >= table_end);
    }
}
