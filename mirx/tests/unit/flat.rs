use super::*;
use alloc::vec;

static RGB565_2X1: [u8; 4] = [0x00, 0xF8, 0xE0, 0x07];

fn rgb565_2x1_input() -> FlatImageInput<'static> {
    FlatImageInput {
        width: 2,
        height: 1,
        stride: 4,
        format: ColorFormat::RGB565,
        main: &RGB565_2X1,
        extra: None,
    }
}

#[test]
fn flat_round_trip_rgb565() {
    let input = rgb565_2x1_input();
    let encoded = encode_flat(&input);
    let parsed = parse_flat(&encoded).unwrap();
    assert_eq!(parsed.width, 2);
    assert_eq!(parsed.height, 1);
    assert_eq!(parsed.stride, 4);
    assert_eq!(parsed.format, ColorFormat::RGB565);
    assert_eq!(parsed.main, input.main);
    assert!(parsed.extra.is_none());
}

#[test]
fn flat_round_trip_indexed_with_palette() {
    // I4: 4-bit indices, 16-entry palette, 8 pixels in 4 bytes
    static PIXELS: [u8; 4] = [0x12, 0x34, 0x56, 0x78];
    static PALETTE: [u8; 64] = [0xFF; 64];

    let input = FlatImageInput {
        width: 8,
        height: 1,
        stride: 4,
        format: ColorFormat::I4,
        main: &PIXELS,
        extra: Some(&PALETTE),
    };
    let encoded = encode_flat(&input);
    let parsed = parse_flat(&encoded).unwrap();
    assert_eq!(parsed.format, ColorFormat::I4);
    assert_eq!(parsed.main, &PIXELS);
    assert_eq!(parsed.extra, Some(&PALETTE[..]));
}

#[test]
fn flat_round_trip_rgb565a8() {
    // 4x2 image: RGB565 main is stride*h = 8*2 = 16, alpha plane is w*h = 8
    let main = vec![0xAAu8; 16];
    let alpha = vec![0x80u8; 8];

    let input = FlatImageInput {
        width: 4,
        height: 2,
        stride: 8,
        format: ColorFormat::RGB565A8,
        main: &main,
        extra: Some(&alpha),
    };
    let encoded = encode_flat(&input);
    let parsed = parse_flat(&encoded).unwrap();
    assert_eq!(parsed.format, ColorFormat::RGB565A8);
    assert_eq!(parsed.main, main.as_slice());
    assert_eq!(parsed.extra, Some(alpha.as_slice()));
}

#[test]
fn flat_zero_copy_main_borrow() {
    let input = rgb565_2x1_input();
    let encoded = encode_flat(&input);
    let parsed = parse_flat(&encoded).unwrap();
    // Parsed `main` must be a slice into `encoded`, not a fresh Vec.
    let main_ptr = parsed.main.as_ptr();
    let buf_start = encoded.as_ptr();
    let offset = main_ptr as usize - buf_start as usize;
    assert_eq!(offset, FLAT_HEADER_LEN);
}

#[test]
fn truncated_buffer_is_rejected() {
    let input = rgb565_2x1_input();
    let encoded = encode_flat(&input);
    let truncated = &encoded[..encoded.len() - 1];
    assert!(matches!(parse_flat(truncated), Err(ParseError::Truncated)));
}

#[test]
fn header_crc_mismatch_is_rejected() {
    let input = rgb565_2x1_input();
    let mut encoded = encode_flat(&input);
    // Flip a header bit before the CRC field — CRC will mismatch
    encoded[12] ^= 0xFF;
    assert!(matches!(
        parse_flat(&encoded),
        Err(ParseError::HeaderCrcMismatch { .. })
    ));
}

#[test]
fn unknown_color_format_is_rejected() {
    let input = rgb565_2x1_input();
    let mut encoded = encode_flat(&input);
    encoded[8] = 0x99;
    // Recompute CRC so we hit the format check, not the CRC check
    let crc = crc32(&encoded[..24]);
    encoded[24..28].copy_from_slice(&crc.to_le_bytes());
    assert!(matches!(
        parse_flat(&encoded),
        Err(ParseError::UnknownColorFormat(0x99))
    ));
}

#[test]
fn reserved_bytes_must_be_zero() {
    let input = rgb565_2x1_input();
    let mut encoded = encode_flat(&input);
    encoded[9] = 0x42;
    let crc = crc32(&encoded[..24]);
    encoded[24..28].copy_from_slice(&crc.to_le_bytes());
    assert!(matches!(
        parse_flat(&encoded),
        Err(ParseError::ReservedNonZero)
    ));
}

#[test]
fn wrong_layout_is_rejected() {
    let input = rgb565_2x1_input();
    let mut encoded = encode_flat(&input);
    encoded[6] = 0x01;
    // Recompute CRC after layout change so we hit the layout check
    let crc = crc32(&encoded[..24]);
    encoded[24..28].copy_from_slice(&crc.to_le_bytes());
    assert!(matches!(
        parse_flat(&encoded),
        Err(ParseError::UnknownLayout(0x01))
    ));
}
