use super::*;
use alloc::vec;

#[test]
fn chunk_round_trip_rgb565() {
    let pixels = vec![0u8; 32]; // 4x4 RGB565 = stride 8, 4 rows
    let input = ImageChunkInput {
        width: 4,
        height: 4,
        format: ColorFormat::RGB565,
        stride: 8,
        main: &pixels,
        extra: None,
    };
    let encoded = encode_chunk_image(&input);
    let parsed = parse_chunk(&encoded).unwrap();
    assert_eq!(parsed.header.chunk_count, 1);
    assert_eq!(parsed.header.primary_chunk_type, chunk_type::IMAGE);
    assert_eq!(
        parsed.header.primary_sample_layout,
        crate::image::SampleLayout::RGB565.raw()
    );
    assert_eq!(parsed.header.primary_width, 4);
    assert_eq!(parsed.header.primary_height, 4);
    assert_eq!(parsed.header.primary_stride, 8);

    let img = parsed.primary_image.unwrap();
    assert_eq!(img.width, 4);
    assert_eq!(img.height, 4);
    assert_eq!(img.format, ColorFormat::RGB565);
    assert_eq!(img.stride, 8);
    assert_eq!(img.data, pixels.as_slice());
    assert!(img.extra.is_none());
}

#[test]
fn chunk_round_trip_rgb565a8() {
    let main = vec![0xAAu8; 32]; // 4x4 RGB565
    let alpha = vec![0x80u8; 16]; // 4x4 A8
    let input = ImageChunkInput {
        width: 4,
        height: 4,
        format: ColorFormat::RGB565A8,
        stride: 8,
        main: &main,
        extra: Some(&alpha),
    };
    let encoded = encode_chunk_image(&input);
    let parsed = parse_chunk(&encoded).unwrap();
    let img = parsed.primary_image.unwrap();
    assert_eq!(img.data, main.as_slice());
    assert_eq!(img.extra, Some(alpha.as_slice()));
}

#[test]
fn chunk_zero_copy_data_borrow() {
    let pixels = vec![0u8; 8];
    let input = ImageChunkInput {
        width: 2,
        height: 2,
        format: ColorFormat::RGB565,
        stride: 4,
        main: &pixels,
        extra: None,
    };
    let encoded = encode_chunk_image(&input);
    let parsed = parse_chunk(&encoded).unwrap();
    let img = parsed.primary_image.unwrap();
    let img_ptr = img.data.as_ptr();
    let buf_start = encoded.as_ptr();
    let offset = img_ptr as usize - buf_start as usize;
    let payload_offset = parsed.entries[0].chunk_offset as usize;
    let payload = &encoded[payload_offset..];
    assert_eq!(
        offset,
        payload_offset + crate::image::test_support::data_offset(payload)
    );
}

#[test]
fn chunk_truncated_buffer_is_rejected() {
    let pixels = vec![0u8; 8];
    let input = ImageChunkInput {
        width: 2,
        height: 2,
        format: ColorFormat::RGB565,
        stride: 4,
        main: &pixels,
        extra: None,
    };
    let encoded = encode_chunk_image(&input);
    let truncated = &encoded[..encoded.len() - 1];
    assert!(matches!(parse_chunk(truncated), Err(ParseError::Truncated)));
}

#[test]
fn chunk_header_crc_mismatch_is_rejected() {
    let pixels = vec![0u8; 8];
    let input = ImageChunkInput {
        width: 2,
        height: 2,
        format: ColorFormat::RGB565,
        stride: 4,
        main: &pixels,
        extra: None,
    };
    let mut encoded = encode_chunk_image(&input);
    encoded[24] ^= 0xFF; // tweak primary_width hint before CRC field
    assert!(matches!(
        parse_chunk(&encoded),
        Err(ParseError::HeaderCrcMismatch { .. })
    ));
}

#[test]
fn raw_chunk_access_rejects_coded_sections() {
    let pixels = vec![0u8; 8];
    let input = ImageChunkInput {
        width: 2,
        height: 2,
        format: ColorFormat::RGB565,
        stride: 4,
        main: &pixels,
        extra: None,
    };
    let mut encoded = encode_chunk_image(&input);
    encoded[60 + crate::media::MEDIA_HEADER_LEN] =
        crate::media::MediaSectionKind::CODINGS.raw() as u8;
    crate::image::test_support::refresh_crc(&mut encoded[60..]);
    assert!(matches!(
        parse_chunk(&encoded),
        Err(ParseError::InvalidImage(crate::ImagePayloadError::Media(
            crate::image::RawImageViewError::UnexpectedSection(
                crate::media::MediaSectionKind::CODINGS
            )
        )))
    ));
}

#[test]
fn chunk_rejects_out_of_bounds_image_sections() {
    let mut encoded = encode_chunk_image(&ImageChunkInput {
        width: 2,
        height: 2,
        format: ColorFormat::RGB565,
        stride: 4,
        main: &[0; 8],
        extra: None,
    });
    // DATA is the second directory entry. Its byte range must stay inside
    // the payload even when an attacker recomputes the checksum.
    let data_size = 60 + crate::media::MEDIA_HEADER_LEN + crate::media::MEDIA_SECTION_LEN + 8;
    encoded[data_size..data_size + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    crate::image::test_support::refresh_crc(&mut encoded[60..]);
    assert!(matches!(
        parse_chunk(&encoded),
        Err(ParseError::InvalidImage(crate::ImagePayloadError::Media(
            crate::image::RawImageViewError::Media(_)
        )))
    ));
}

#[test]
fn generic_chunk_round_trips_font_payload() {
    let payload: Vec<u8> = (0u8..32).collect();
    let encoded = encode_chunk_generic(chunk_type::FONT, ChunkEntry::FLAG_CRITICAL, &payload);
    let parsed = parse_chunk(&encoded).unwrap();
    assert_eq!(parsed.entries.len(), 1);
    let entry = parsed.entries[0];
    assert_eq!(entry.chunk_type, chunk_type::FONT);
    assert!(entry.is_critical());
    assert!(parsed.primary_image.is_none());
    let slice = parsed.chunk_payload(&encoded, chunk_type::FONT).unwrap();
    assert_eq!(slice, payload.as_slice());
}

#[test]
fn encode_chunks_round_trips_multiple_font_chunks() {
    let a: Vec<u8> = (0u8..16).collect();
    let b: Vec<u8> = (100u8..140).collect();
    let c: Vec<u8> = vec![0xEE; 8];
    let encoded = encode_chunks(&[
        (chunk_type::FONT, ChunkEntry::FLAG_CRITICAL, &a),
        (chunk_type::FONT, ChunkEntry::FLAG_CRITICAL, &b),
        (chunk_type::META, 0, &c),
    ]);
    let parsed = parse_chunk(&encoded).unwrap();
    assert_eq!(parsed.entries.len(), 3);

    // Both FONT faces come back in table order.
    let fonts: Vec<&[u8]> = parsed.chunk_payloads(&encoded, chunk_type::FONT).collect();
    assert_eq!(fonts.len(), 2);
    assert_eq!(fonts[0], a.as_slice());
    assert_eq!(fonts[1], b.as_slice());

    // chunk_payload still returns the first match.
    assert_eq!(
        parsed.chunk_payload(&encoded, chunk_type::FONT).unwrap(),
        a.as_slice()
    );
    assert_eq!(
        parsed.chunk_payload(&encoded, chunk_type::META).unwrap(),
        c.as_slice()
    );
}

#[test]
fn encode_chunks_empty_is_valid_header() {
    let encoded = encode_chunks(&[]);
    let parsed = parse_chunk(&encoded).unwrap();
    assert_eq!(parsed.entries.len(), 0);
}

#[test]
fn critical_vector_chunk_is_accepted() {
    let payload: Vec<u8> = (0u8..24).collect();
    let encoded = encode_chunk_generic(chunk_type::VECTOR, ChunkEntry::FLAG_CRITICAL, &payload);
    let parsed = parse_chunk(&encoded).unwrap();
    let entry = parsed.entries[0];
    assert_eq!(entry.chunk_type, chunk_type::VECTOR);
    assert!(entry.is_critical());
    let slice = parsed.chunk_payload(&encoded, chunk_type::VECTOR).unwrap();
    assert_eq!(slice, payload.as_slice());
}
