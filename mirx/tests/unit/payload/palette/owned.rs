use super::*;
use alloc::vec;

fn sample() -> Palette {
    Palette::from_colors(vec![
        Color::rgba(0x10, 0x20, 0x30, 0x40),
        Color::rgba(0xaa, 0xbb, 0xcc, 0xdd),
        Color::rgba(0x10, 0x20, 0x30, 0x40),
    ])
}

struct RejectDecodeReserve;

impl DecodeAllocator for RejectDecodeReserve {
    fn reserve_colors(&mut self, _: &mut Vec<Color>, _: usize) -> Result<(), PaletteDecodeError> {
        Err(PaletteDecodeError::AllocationFailed)
    }
}

#[test]
fn owned_decode_and_canonical_encode_preserve_order_and_duplicates() {
    let palette = sample();
    let payload = palette.encode().unwrap();
    assert_eq!(payload.len(), 24);
    assert_eq!(payload[..8], [1, 0x61, 0, 0, 3, 0, 0, 0]);
    assert_eq!(
        &payload[8..20],
        &[
            0x10, 0x20, 0x30, 0x40, 0xaa, 0xbb, 0xcc, 0xdd, 0x10, 0x20, 0x30, 0x40
        ]
    );
    assert_eq!(
        Palette::decode_with_limits(&payload, &PayloadLimits::HOST),
        Ok(palette.clone())
    );
    assert!(palette.payload_plan().unwrap().equals_payload(&payload));

    let empty = Palette::new();
    let payload = empty.encode().unwrap();
    assert_eq!(payload.len(), 12);
    assert_eq!(
        Palette::decode_with_limits(&payload, &PayloadLimits::EMBEDDED),
        Ok(empty)
    );
}

#[test]
fn owned_budget_precedes_crc_and_decode_reserve() {
    let payload = sample().encode().unwrap();
    let limit = size_of::<Color>() * 3 - 1;
    let limits = PayloadLimits::HOST.with_max_decoded_bytes(limit);
    assert_eq!(
        Palette::decode_with_limits(&payload, &limits),
        Err(PaletteDecodeError::DecodedBytesLimitExceeded {
            needed: size_of::<Color>() * 3,
            limit,
        })
    );

    let mut corrupt = payload.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0x80;
    assert_eq!(
        Palette::decode_with_limits(&corrupt, &limits),
        Err(PaletteDecodeError::DecodedBytesLimitExceeded {
            needed: size_of::<Color>() * 3,
            limit,
        })
    );

    let layout = validate_payload_layout(&payload, &PayloadLimits::HOST).unwrap();
    let view = layout.validate_crc().unwrap();
    assert_eq!(
        decode_view_with_allocator(view, &mut RejectDecodeReserve),
        Err(PaletteDecodeError::AllocationFailed)
    );
}

#[test]
fn positional_crud_and_move_are_exact_and_failure_atomic() {
    let a = Color::rgba(1, 2, 3, 4);
    let b = Color::rgba(5, 6, 7, 8);
    let c = Color::rgba(9, 10, 11, 12);
    let d = Color::rgba(13, 14, 15, 16);
    let mut palette = Palette::from_colors(vec![a, b, c]);

    palette.push(d).unwrap();
    palette.move_color(3, 1).unwrap();
    assert_eq!(palette.colors, [a, d, b, c]);
    assert_eq!(palette.replace(2, a), Ok(b));
    assert_eq!(palette.colors, [a, d, a, c]);
    assert_eq!(palette.remove(1), Ok(d));
    assert_eq!(palette.colors, [a, a, c]);
    palette.move_color(2, 0).unwrap();
    assert_eq!(palette.colors, [c, a, a]);
    palette.move_color(0, 2).unwrap();
    assert_eq!(palette.colors, [a, a, c]);
    palette.move_color(1, 1).unwrap();
    assert_eq!(palette.colors, [a, a, c]);

    let snapshot = palette.clone();
    assert_eq!(
        palette.insert(4, d),
        Err(PaletteMutationError::IndexOutOfBounds { index: 4, len: 3 })
    );
    for error in [
        palette.replace(3, d).unwrap_err(),
        palette.remove(3).unwrap_err(),
        palette.move_color(3, 0).unwrap_err(),
        palette.move_color(0, 3).unwrap_err(),
    ] {
        assert_eq!(
            error,
            PaletteMutationError::IndexOutOfBounds { index: 3, len: 3 }
        );
        assert_eq!(palette, snapshot);
    }

    assert_eq!(
        palette.insert_with(0, d, |_: &mut Vec<Color>| Err(
            PaletteMutationError::AllocationFailed
        )),
        Err(PaletteMutationError::AllocationFailed)
    );
    assert_eq!(palette, snapshot);
}

#[test]
fn encode_into_is_atomic_suffix_safe_and_reserve_fallible() {
    let palette = sample();
    let needed = palette.encoded_len().unwrap();
    let mut short = vec![0xa5; needed - 1];
    let before = short.clone();
    assert_eq!(
        palette.encode_into(&mut short),
        Err(PaletteEncodeError::BufferTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(short, before);

    let mut out = vec![0xa5; needed + 7];
    assert_eq!(palette.encode_into(&mut out), Ok(needed));
    assert_eq!(&out[needed..], &[0xa5; 7]);
    assert_eq!(
        Palette::decode_with_limits(&out[..needed], &PayloadLimits::HOST),
        Ok(palette.clone())
    );

    assert_eq!(
        palette.encode_payload_with(|_, _| Err(PaletteEncodeError::AllocationFailed)),
        Err(PaletteEncodeError::AllocationFailed)
    );
}

#[test]
fn sizing_and_limit_helpers_cover_wire_boundaries() {
    assert_eq!(checked_color_count(u32::MAX as usize), Ok(u32::MAX));
    if usize::BITS > 32 {
        let overflow = u32::MAX as usize + 1;
        assert_eq!(
            checked_color_count(overflow),
            Err(PaletteEncodeError::ColorCountOverflow { actual: overflow })
        );
    }
    assert_eq!(
        checked_decoded_bytes(usize::MAX),
        Err(PaletteDecodeError::SizeOverflow)
    );

    let palette = sample();
    let plan = palette.payload_plan().unwrap();
    let exact = PayloadLimits::HOST
        .with_max_palette_colors(3)
        .with_max_decoded_bytes(size_of::<Color>() * 3);
    assert_eq!(plan.validate_limits(&exact), Ok(()));
    assert_eq!(
        plan.validate_limits(&exact.with_max_palette_colors(2)),
        Err(PaletteDecodeError::TooManyColors { count: 3, limit: 2 })
    );
    assert!(matches!(
        plan.validate_limits(&exact.with_max_decoded_bytes(size_of::<Color>() * 3 - 1)),
        Err(PaletteDecodeError::DecodedBytesLimitExceeded { .. })
    ));

    let payload = palette.encode().unwrap();
    let mut wrong_header = payload.clone();
    wrong_header[2] = 1;
    assert!(!plan.equals_payload(&wrong_header));
    let mut wrong_color = payload.clone();
    wrong_color[8] ^= 1;
    assert!(!plan.equals_payload(&wrong_color));
    let mut wrong_crc = payload.clone();
    *wrong_crc.last_mut().unwrap() ^= 1;
    assert!(!plan.equals_payload(&wrong_crc));
    assert!(!plan.equals_payload(&payload[..payload.len() - 1]));
}
