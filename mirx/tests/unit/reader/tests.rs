use super::*;

fn flat_header(minor: u8, flags: u8) -> [u8; FLAT_HEADER_LEN] {
    let mut bytes = [0; FLAT_HEADER_LEN];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4] = VERSION_MAJOR;
    bytes[5] = minor;
    bytes[6] = Layout::Flat.to_u8();
    bytes[7] = flags;
    bytes[8] = crate::ColorFormat::RGB565.to_u8();
    bytes[12..16].copy_from_slice(&2u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&4u32.to_le_bytes());
    let checksum = crc32(&bytes[..24]);
    bytes[24..28].copy_from_slice(&checksum.to_le_bytes());
    bytes
}

fn flat_file(minor: u8, flags: u8) -> alloc::vec::Vec<u8> {
    let mut bytes = alloc::vec::Vec::from(flat_header(minor, flags));
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

fn chunk_header(minor: u8, flags: u8) -> [u8; CHUNK_FILE_HEADER_LEN] {
    let mut bytes = [0; CHUNK_FILE_HEADER_LEN];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4] = VERSION_MAJOR;
    bytes[5] = minor;
    bytes[6] = Layout::Chunk.to_u8();
    bytes[7] = flags;
    bytes[8..10].copy_from_slice(&0u16.to_le_bytes());
    bytes[12..16].copy_from_slice(&44u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&44u32.to_le_bytes());
    let checksum = crc32(&bytes[..40]);
    bytes[40..44].copy_from_slice(&checksum.to_le_bytes());
    bytes
}

#[test]
fn opens_flat_and_chunk_headers_without_allocation() {
    let flat = flat_file(VERSION_MINOR, 0);
    let reader = Reader::open(&flat).unwrap();
    assert_eq!(reader.layout(), Layout::Flat);
    assert_eq!(reader.source().as_ptr(), flat.as_ptr());
    assert!(matches!(reader.header(), ContainerHeader::Flat(_)));

    let chunk = chunk_header(VERSION_MINOR, 0);
    let reader = Reader::open(&chunk).unwrap();
    assert_eq!(reader.layout(), Layout::Chunk);
    assert!(matches!(reader.header(), ContainerHeader::Chunk(_)));
}

#[test]
fn rejects_common_header_failures() {
    assert_eq!(
        Reader::open(&MAGIC),
        Err(ReadError::Truncated {
            needed: FILE_HEADER_LEN,
            available: MAGIC.len(),
        })
    );

    let mut bad_magic = flat_header(VERSION_MINOR, 0);
    bad_magic[0] = b'X';
    assert_eq!(Reader::open(&bad_magic), Err(ReadError::BadMagic));

    let mut bad_version = flat_header(VERSION_MINOR, 0);
    bad_version[4] = VERSION_MAJOR + 1;
    assert!(matches!(
        Reader::open(&bad_version),
        Err(ReadError::UnsupportedVersion { .. })
    ));

    let mut bad_layout = flat_header(VERSION_MINOR, 0);
    bad_layout[6] = 0xff;
    assert_eq!(
        Reader::open(&bad_layout),
        Err(ReadError::UnknownLayout(0xff))
    );
}

#[test]
fn rejects_layout_header_truncation_and_crc_mismatch() {
    let flat = flat_header(VERSION_MINOR, 0);
    assert_eq!(
        Reader::open(&flat[..FLAT_HEADER_LEN - 1]),
        Err(ReadError::Truncated {
            needed: FLAT_HEADER_LEN,
            available: FLAT_HEADER_LEN - 1,
        })
    );

    let chunk = chunk_header(VERSION_MINOR, 0);
    assert_eq!(
        Reader::open(&chunk[..CHUNK_FILE_HEADER_LEN - 1]),
        Err(ReadError::Truncated {
            needed: CHUNK_FILE_HEADER_LEN,
            available: CHUNK_FILE_HEADER_LEN - 1,
        })
    );

    let mut bad_crc = flat;
    bad_crc[12] ^= 1;
    assert!(matches!(
        Reader::open(&bad_crc),
        Err(ReadError::HeaderCrcMismatch { .. })
    ));
}

#[test]
fn rejects_reserved_bytes_and_unsupported_header_semantics() {
    for offset in [9, 10, 11] {
        let mut current = flat_header(VERSION_MINOR, 0);
        current[offset] = 1;
        let checksum = crc32(&current[..24]);
        current[24..28].copy_from_slice(&checksum.to_le_bytes());
        assert_eq!(
            Reader::open(&current),
            Err(ReadError::ReservedNonZero { offset })
        );
    }

    for offset in [10, 11, 36, 37, 38, 39] {
        let mut current = chunk_header(VERSION_MINOR, 0);
        current[offset] = 1;
        let checksum = crc32(&current[..40]);
        current[40..44].copy_from_slice(&checksum.to_le_bytes());
        assert_eq!(
            Reader::open(&current),
            Err(ReadError::ReservedNonZero { offset })
        );
    }

    let higher_minor = flat_file(VERSION_MINOR + 1, 0);
    assert!(matches!(
        Reader::open(&higher_minor),
        Err(ReadError::UnsupportedVersion { .. })
    ));

    let flagged = flat_file(VERSION_MINOR, 0x80);
    assert_eq!(
        Reader::open(&flagged),
        Err(ReadError::ReservedNonZero { offset: 7 })
    );
}
