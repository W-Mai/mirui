use alloc::{vec, vec::Vec};
use core::mem::{needs_drop, size_of};

use super::*;
use crate::header::chunk_type;
use crate::{ChunkType, Reader, crc32, encode_chunks};

fn palette_payload(colors: &[u8]) -> Vec<u8> {
    assert!(colors.chunks_exact(COLOR_LEN).remainder().is_empty());
    let mut covered = vec![0; HEADER_LEN];
    covered[0] = 1;
    covered[1] = ColorFormat::RGBA8888.to_u8();
    covered[4..8].copy_from_slice(
        &u32::try_from(colors.len() / COLOR_LEN)
            .unwrap()
            .to_le_bytes(),
    );
    covered.extend_from_slice(colors);
    let checksum = crc32(&covered);
    covered.extend_from_slice(&checksum.to_le_bytes());
    covered
}

fn refresh_crc(payload: &mut [u8]) {
    let crc_offset = payload.len() - 4;
    let checksum = crc32(&payload[..crc_offset]);
    payload[crc_offset..].copy_from_slice(&checksum.to_le_bytes());
}

#[test]
fn opens_empty_and_ordered_duplicate_straight_rgba_tables() {
    let empty_payload = palette_payload(&[]);
    let empty = PaletteView::open(&empty_payload, &PayloadLimits::EMBEDDED).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert!(empty.colors().as_bytes().is_empty());

    let rgba = [
        0x10, 0x20, 0x30, 0x40, 0xaa, 0xbb, 0xcc, 0xdd, 0x10, 0x20, 0x30, 0x40,
    ];
    let payload = palette_payload(&rgba);
    let palette = PaletteView::open(&payload, &PayloadLimits::EMBEDDED).unwrap();

    assert_eq!(palette.len(), 3);
    assert_eq!(palette.colors().as_bytes(), rgba);
    assert_eq!(
        palette.colors().as_bytes().as_ptr(),
        payload[HEADER_LEN..].as_ptr()
    );
    assert_eq!(
        palette.colors().iter().collect::<Vec<_>>(),
        vec![
            crate::types::Color::rgba(0x10, 0x20, 0x30, 0x40),
            crate::types::Color::rgba(0xaa, 0xbb, 0xcc, 0xdd),
            crate::types::Color::rgba(0x10, 0x20, 0x30, 0x40),
        ]
    );
    assert!(!needs_drop::<PaletteView<'_>>());
    assert!(size_of::<PaletteView<'_>>() <= 16);
}

#[test]
fn enforces_color_budget_without_charging_owned_decode_bytes() {
    let payload = palette_payload(&[0; 12]);
    let limits = PayloadLimits::EMBEDDED
        .with_max_palette_colors(3)
        .with_max_decoded_bytes(0);
    assert!(PaletteView::open(&payload, &limits).is_ok());
    assert_eq!(
        PaletteView::open(&payload, &limits.with_max_palette_colors(2)),
        Err(PaletteDecodeError::TooManyColors { count: 3, limit: 2 })
    );
}

#[test]
fn validates_header_and_count_before_crc() {
    let complete = palette_payload(&[]);
    for available in 0..complete.len() {
        let expected_needed = if available == 0 { 1 } else { complete.len() };
        assert_eq!(
            PaletteView::open(&complete[..available], &PayloadLimits::HOST),
            Err(PaletteDecodeError::Truncated {
                needed: expected_needed,
                available,
            })
        );
    }

    let mut payload = palette_payload(&[]);
    payload[0] = 2;
    assert_eq!(
        PaletteView::open(&payload, &PayloadLimits::HOST),
        Err(PaletteDecodeError::UnsupportedVersion(2))
    );

    let mut payload = palette_payload(&[]);
    payload[1] = ColorFormat::BGRA8888.to_u8();
    assert_eq!(
        PaletteView::open(&payload, &PayloadLimits::HOST),
        Err(PaletteDecodeError::UnsupportedColorFormat(
            ColorFormat::BGRA8888.to_u8()
        ))
    );

    let mut payload = palette_payload(&[]);
    payload[2..4].copy_from_slice(&0x8001u16.to_le_bytes());
    assert_eq!(
        PaletteView::open(&payload, &PayloadLimits::HOST),
        Err(PaletteDecodeError::UnknownFlags(0x8001))
    );

    let mut payload = palette_payload(&[]);
    payload[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        PaletteView::open(&payload, &PayloadLimits::HOST),
        Err(PaletteDecodeError::TooManyColors {
            count: u32::MAX,
            limit: PayloadLimits::HOST.max_palette_colors(),
        })
    );
    assert_eq!(
        PaletteView::open(
            &payload,
            &PayloadLimits::HOST.with_max_palette_colors(u32::MAX),
        ),
        Err(PaletteDecodeError::SizeOverflow)
    );
}

#[test]
fn exact_length_precedes_crc_and_crc_covers_header_and_colors() {
    let payload = palette_payload(&[1, 2, 3, 4]);

    let mut short = payload.clone();
    short.pop();
    assert_eq!(
        PaletteView::open(&short, &PayloadLimits::HOST),
        Err(PaletteDecodeError::PayloadLengthMismatch {
            expected: payload.len(),
            actual: short.len(),
        })
    );

    let mut trailing = payload.clone();
    trailing.push(0);
    assert_eq!(
        PaletteView::open(&trailing, &PayloadLimits::HOST),
        Err(PaletteDecodeError::PayloadLengthMismatch {
            expected: payload.len(),
            actual: trailing.len(),
        })
    );

    for index in 1..payload.len() {
        let mut corrupted = payload.clone();
        corrupted[index] ^= 0x80;
        if index < 8 {
            continue;
        }
        assert!(matches!(
            PaletteView::open(&corrupted, &PayloadLimits::HOST),
            Err(PaletteDecodeError::CrcMismatch { .. })
        ));
    }

    let mut count_mismatch = payload.clone();
    count_mismatch[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        PaletteView::open(&count_mismatch, &PayloadLimits::HOST),
        Err(PaletteDecodeError::PayloadLengthMismatch {
            expected: 12,
            actual: payload.len(),
        })
    );

    let mut valid_change = payload.clone();
    valid_change[8] ^= 0x80;
    refresh_crc(&mut valid_change);
    assert_eq!(
        PaletteView::open(&valid_change, &PayloadLimits::HOST)
            .unwrap()
            .colors()
            .as_bytes(),
        &[0x81, 2, 3, 4]
    );
}

#[test]
fn chunk_accessor_is_typed_and_preserves_source_identity() {
    let payload = palette_payload(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let bytes = encode_chunks(&[(chunk_type::PALETTE, 0, &payload)]);
    let reader = Reader::open(&bytes).unwrap();
    let chunk = reader.chunks().next().unwrap();
    let palette = chunk.palette(&PayloadLimits::EMBEDDED).unwrap().unwrap();

    assert_eq!(chunk.chunk_type(), ChunkType::PALETTE);
    assert_eq!(
        palette.colors().as_bytes(),
        &payload[HEADER_LEN..HEADER_LEN + 8]
    );
    assert_eq!(
        palette.colors().as_bytes().as_ptr(),
        chunk.payload()[HEADER_LEN..].as_ptr()
    );

    let other = encode_chunks(&[(chunk_type::META, 0, b"not a palette")]);
    let other = Reader::open(&other).unwrap().chunks().next().unwrap();
    assert_eq!(other.palette(&PayloadLimits::EMBEDDED), Ok(None));
}
