use super::*;

#[test]
fn rtf_binary_groups_and_escaped_delimiters_do_not_end_the_record() {
    for content in [
        b"{\\rtf1 hello}".as_slice(),
        br"{\rtf1 {\b bold} \{literal\} \'7b}",
        b"{\\rtf1 \\bin4 }\0{}tail}",
        br"{\rtf1 \u-1234?}",
    ] {
        let mut padded = content.to_vec();
        padded.extend_from_slice(&[0, 0xff, b'}']);
        assert_eq!(rtf(&padded).unwrap(), content);
        for end in 0..content.len() {
            assert!(rtf(&content[..end]).is_err());
        }
    }
    for invalid in [
        br"{\rtf1\bin-1 x}".as_slice(),
        br"{\rtf1\bin x}",
        br"{\rtf1\bin9 a}",
        br"{\rtf1\'xx}",
        b"{\\rtf1 \0}",
    ] {
        assert!(rtf(invalid).is_err());
    }
}

#[test]
fn png_chunks_delimit_encoded_bytes_without_parsing_compressed_pixels() {
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, payload) in [
        (b"IHDR", &[0u8; 13][..]),
        (b"IDAT", &[1, 2, 3][..]),
        (b"IEND", &[][..]),
    ] {
        data.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        data.extend_from_slice(kind);
        data.extend_from_slice(payload);
        data.extend_from_slice(&[0; 4]);
    }
    let length = data.len();
    for end in 0..length {
        assert!(png(&data[..end]).is_err());
    }
    data.extend_from_slice(&[0xff; 16]);
    assert_eq!(png(&data).unwrap().len(), length);
    data[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(png(&data).is_err());
}
