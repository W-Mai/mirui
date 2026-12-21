use super::*;

#[test]
fn parse_minimal_flat_prefix() {
    let mut buf = [0u8; FILE_HEADER_LEN];
    buf[..4].copy_from_slice(&MAGIC);
    buf[4] = 1;
    buf[5] = 0;
    buf[6] = 0x00;
    buf[7] = 0;
    let header = FileHeader::parse(&buf).unwrap();
    assert_eq!(header.version_major, 1);
    assert_eq!(header.version_minor, 0);
    assert_eq!(header.layout, Layout::Flat);
    assert_eq!(header.flags, 0);
}

#[test]
fn truncated_buffer_is_rejected() {
    assert_eq!(FileHeader::parse(&[]), Err(ParseError::Truncated));
    assert_eq!(FileHeader::parse(b"MI"), Err(ParseError::Truncated));
}

#[test]
fn bad_magic_is_rejected() {
    let bad = [0u8; FILE_HEADER_LEN];
    assert_eq!(FileHeader::parse(&bad), Err(ParseError::BadMagic));
}

#[test]
fn unsupported_major_version_is_rejected() {
    let mut buf = [0u8; FILE_HEADER_LEN];
    buf[..4].copy_from_slice(&MAGIC);
    buf[4] = 99;
    buf[5] = 0;
    buf[6] = 0x00;
    assert_eq!(
        FileHeader::parse(&buf),
        Err(ParseError::UnsupportedVersion {
            major: 99,
            minor: 0
        })
    );
}

#[test]
fn unknown_layout_is_rejected() {
    let mut buf = [0u8; FILE_HEADER_LEN];
    buf[..4].copy_from_slice(&MAGIC);
    buf[4] = 1;
    buf[5] = 0;
    buf[6] = 0x42;
    assert_eq!(
        FileHeader::parse(&buf),
        Err(ParseError::UnknownLayout(0x42))
    );
}

#[test]
fn write_then_parse_round_trips() {
    let h = FileHeader {
        version_major: 1,
        version_minor: 0,
        layout: Layout::Chunk,
        flags: 0,
    };
    let mut buf = [0u8; FILE_HEADER_LEN];
    h.write_into(&mut buf);
    assert_eq!(FileHeader::parse(&buf), Ok(h));
}

#[test]
fn chunk_entry_critical_bit() {
    let plain = ChunkEntry {
        chunk_type: chunk_type::IMAGE,
        chunk_flags: 0,
        chunk_offset: 0,
        chunk_size: 0,
    };
    assert!(!plain.is_critical());
    let critical = ChunkEntry {
        chunk_flags: ChunkEntry::FLAG_CRITICAL,
        ..plain
    };
    assert!(critical.is_critical());
}
