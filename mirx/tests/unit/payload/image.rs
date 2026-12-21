use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::crc32;
use crate::header::{Layout, MAGIC, VERSION_MAJOR, VERSION_MINOR};
use crate::media::{MEDIA_HEADER_LEN, MediaPayload, MediaPayloadError, MediaSectionKind};
use crate::wire::read_u32_le;
use crate::{ChunkType, ImageChunkInput, Reader, encode_chunk_image, encode_chunks, types::Color};

const FORMATS: [ColorFormat; 16] = [
    ColorFormat::I1,
    ColorFormat::I2,
    ColorFormat::I4,
    ColorFormat::I8,
    ColorFormat::A1,
    ColorFormat::A2,
    ColorFormat::A4,
    ColorFormat::A8,
    ColorFormat::L8,
    ColorFormat::RGB565,
    ColorFormat::RGB565Swapped,
    ColorFormat::RGB565A8,
    ColorFormat::RGB888,
    ColorFormat::XRGB8888,
    ColorFormat::RGBA8888,
    ColorFormat::BGRA8888,
];

fn expected_extra_len(format: ColorFormat) -> usize {
    match format {
        ColorFormat::I1 => 8,
        ColorFormat::I2 => 16,
        ColorFormat::I4 => 64,
        ColorFormat::I8 => 1024,
        ColorFormat::RGB565A8 => 27,
        _ => 0,
    }
}

fn flat_file(format: ColorFormat, width: u32, height: u32, stride: u32) -> Vec<u8> {
    let main_len = usize::try_from(stride.checked_mul(height).unwrap()).unwrap();
    let extra_len = usize::try_from(format.extra_size(width, height, stride).unwrap()).unwrap();
    let mut bytes = vec![0; FLAT_HEADER_LEN + main_len + extra_len];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4] = VERSION_MAJOR;
    bytes[5] = VERSION_MINOR;
    bytes[6] = Layout::Flat.to_u8();
    bytes[8] = format.to_u8();
    bytes[12..16].copy_from_slice(&width.to_le_bytes());
    bytes[16..20].copy_from_slice(&height.to_le_bytes());
    bytes[20..24].copy_from_slice(&stride.to_le_bytes());
    let checksum = crc32(&bytes[..24]);
    bytes[24..28].copy_from_slice(&checksum.to_le_bytes());
    bytes
}

fn first_image(bytes: &[u8]) -> FlatImageView<'_> {
    let reader = Reader::open(bytes).unwrap();
    for chunk in reader.chunks() {
        if let Some(image) = chunk.image().unwrap() {
            return image.raw().unwrap().packed().unwrap();
        }
    }
    panic!("missing IMAGE chunk")
}

#[test]
fn checked_encoder_round_trips_every_format_with_padded_rows() {
    let width = 9;
    let height = 3;
    for format in FORMATS {
        let stride = format.minimum_stride(width).unwrap() + 2;
        let main_len = usize::try_from(stride * height).unwrap();
        let extra_len = expected_extra_len(format);
        assert_eq!(
            usize::try_from(format.extra_size(width, height, stride).unwrap()).unwrap(),
            extra_len,
            "{format:?}"
        );
        let main: Vec<u8> = (0..main_len)
            .map(|index| (index as u8).wrapping_mul(17).wrapping_add(format.to_u8()))
            .collect();
        let extra: Vec<u8> = (0..extra_len)
            .map(|index| (index as u8).wrapping_mul(29).wrapping_add(3))
            .collect();
        let asset = FlatImageAsset::new(width, height, format, stride, Cow::Borrowed(&main));
        let asset = if extra.is_empty() {
            asset
        } else {
            asset.with_extra(Cow::Borrowed(&extra))
        };
        let needed = asset.encoded_len().unwrap();
        assert_eq!(asset.encoded_len(), Ok(needed), "{format:?}");

        let encoded = asset.encode().unwrap();
        let mut output = vec![0xa5; needed + 3];
        assert_eq!(asset.encode_into(&mut output), Ok(needed));
        assert_eq!(&output[..needed], encoded, "{format:?}");
        assert_eq!(&output[needed..], &[0xa5; 3], "{format:?}");
        let raw = RawImageView::open(&encoded).unwrap();
        assert_eq!(raw.plane(0).unwrap().bytes(), main);
        assert!(raw.media().section(MediaSectionKind::PLANES).is_some());

        let image = FlatImageView::open(&encoded).unwrap();
        assert_eq!(
            image,
            FlatImageView::open_at(&encoded, 0).unwrap(),
            "{format:?}"
        );
        assert_eq!(image.width(), width, "{format:?}");
        assert_eq!(image.height(), height, "{format:?}");
        assert_eq!(image.stride(), stride, "{format:?}");
        assert_eq!(image.format(), format);
        assert_eq!(image.main(), main, "{format:?}");
        assert_eq!(
            image.extra(),
            (!extra.is_empty()).then_some(extra.as_slice())
        );
    }

    let empty = FlatImageAsset::new(0, 0, ColorFormat::A8, 0, Cow::Borrowed(&[]))
        .with_extra(Cow::Borrowed(&[]));
    let encoded = empty.encode().unwrap();
    assert_eq!(encoded.len(), 68);
    assert_eq!(FlatImageView::open(&encoded).unwrap().extra(), None);
}

#[test]
fn encode_into_validates_before_capacity_and_is_failure_atomic() {
    let valid = FlatImageAsset::new(2, 1, ColorFormat::RGB565A8, 4, Cow::Borrowed(&[1, 2, 3, 4]))
        .with_extra(Cow::Borrowed(&[5, 6]));
    let needed = valid.encoded_len().unwrap();
    let mut short = vec![0xa5; needed - 1];
    let before = short.clone();
    assert_eq!(
        valid.encode_into(&mut short),
        Err(ImageAssetEncodeError::BufferTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(short, before);

    let bad_main = FlatImageAsset::new(2, 1, ColorFormat::RGB565A8, 4, Cow::Borrowed(&[1, 2, 3]))
        .with_extra(Cow::Borrowed(&[5, 6]));
    let mut output = [0xa5; 8];
    assert_eq!(
        bad_main.encode_into(&mut output),
        Err(ImageAssetEncodeError::InvalidPayload(
            ImagePayloadError::MainPlaneLengthMismatch {
                expected: 4,
                actual: 3,
            }
        ))
    );
    assert_eq!(output, [0xa5; 8]);

    let bad_extra =
        FlatImageAsset::new(2, 1, ColorFormat::RGB565A8, 4, Cow::Borrowed(&[1, 2, 3, 4]))
            .with_extra(Cow::Borrowed(&[5]));
    assert_eq!(
        bad_extra.encode_into(&mut output),
        Err(ImageAssetEncodeError::InvalidPayload(
            ImagePayloadError::ExtraPlaneLengthMismatch {
                expected: 2,
                actual: 1,
            }
        ))
    );
    assert_eq!(output, [0xa5; 8]);

    let bad_stride = FlatImageAsset::new(2, 1, ColorFormat::RGB565, 3, Cow::Borrowed(&[]));
    assert_eq!(
        bad_stride.encode_into(&mut output),
        Err(ImageAssetEncodeError::InvalidPayload(
            ImagePayloadError::StrideTooSmall {
                minimum: 4,
                actual: 3,
            }
        ))
    );
    assert_eq!(output, [0xa5; 8]);
}

#[test]
fn payload_size_arithmetic_checks_wire_boundaries_without_allocating() {
    let geometry_overflow =
        FlatImageAsset::new(u32::MAX, 1, ColorFormat::RGBA8888, 0, Cow::Borrowed(&[]));
    assert_eq!(
        geometry_overflow.encoded_len(),
        Err(ImageAssetEncodeError::InvalidPayload(
            ImagePayloadError::SizeOverflow
        ))
    );
}

#[test]
fn indexed_images_share_borrowed_ordered_inline_palette_views() {
    for (format, entries) in [
        (ColorFormat::I1, 2usize),
        (ColorFormat::I2, 4),
        (ColorFormat::I4, 16),
        (ColorFormat::I8, 256),
    ] {
        let width = 3;
        let height = 2;
        let stride = format.minimum_stride(width).unwrap() + 1;
        let main = vec![0x5a; usize::try_from(stride * height).unwrap()];
        assert_eq!(format.palette_entries(), Some(entries as u32));
        let rgba: Vec<u8> = (0..entries)
            .flat_map(|index| {
                let index = index as u8;
                [
                    index,
                    index.wrapping_mul(3),
                    index.wrapping_add(17),
                    index.wrapping_mul(5),
                ]
            })
            .collect();

        let asset = FlatImageAsset::new(width, height, format, stride, Cow::Borrowed(&main))
            .with_extra(Cow::Borrowed(&rgba));
        let payload = asset.encode().unwrap();
        let image = FlatImageView::open(&payload).unwrap();
        let palette = image.inline_palette().unwrap();

        assert_eq!(palette.len(), entries, "{format:?}");
        assert_eq!(palette.as_bytes(), rgba, "{format:?}");
        assert_eq!(palette.as_bytes().as_ptr(), image.extra().unwrap().as_ptr());
        assert_eq!(
            palette.get(entries - 1),
            Some(Color::rgba(
                (entries - 1) as u8,
                ((entries - 1) as u8).wrapping_mul(3),
                ((entries - 1) as u8).wrapping_add(17),
                ((entries - 1) as u8).wrapping_mul(5),
            )),
            "{format:?}"
        );
        assert_eq!(palette.iter().len(), entries, "{format:?}");

        let chunked = encode_chunks(&[(ChunkType::IMAGE.raw(), 0, payload.as_slice())]);
        let chunk_image = first_image(&chunked);
        let chunk_palette = chunk_image.inline_palette().unwrap();
        assert_eq!(chunk_palette, palette, "{format:?}");
        assert_eq!(
            chunk_palette.as_bytes().as_ptr(),
            chunk_image.extra().unwrap().as_ptr(),
            "{format:?}"
        );

        let mut flat = flat_file(format, width, height, stride);
        let extra_start = FLAT_HEADER_LEN + main.len();
        flat[FLAT_HEADER_LEN..extra_start].copy_from_slice(&main);
        flat[extra_start..].copy_from_slice(&rgba);
        let flat_image = Reader::open(&flat).unwrap().flat_image().unwrap();
        let flat_palette = flat_image.inline_palette().unwrap();
        assert_eq!(flat_palette.as_bytes(), rgba, "{format:?}");
        assert_eq!(
            flat_palette.as_bytes().as_ptr(),
            flat[extra_start..].as_ptr()
        );

        let zero = FlatImageAsset::new(0, 0, format, 0, Cow::Borrowed(&[]))
            .with_extra(Cow::Borrowed(&rgba));
        assert_eq!(
            FlatImageView::open(&zero.encode().unwrap())
                .unwrap()
                .inline_palette()
                .unwrap()
                .len(),
            entries,
            "{format:?}"
        );
    }

    for format in FORMATS {
        if format.palette_entries().is_some() {
            continue;
        }
        let width = 2;
        let height = 2;
        let stride = format.minimum_stride(width).unwrap();
        let main = vec![0; usize::try_from(stride * height).unwrap()];
        let extra =
            vec![0; usize::try_from(format.extra_size(width, height, stride).unwrap()).unwrap()];
        let asset = FlatImageAsset::new(width, height, format, stride, Cow::Borrowed(&main));
        let asset = if extra.is_empty() {
            asset
        } else {
            asset.with_extra(Cow::Borrowed(extra.as_slice()))
        };
        let payload = asset.encode().unwrap();
        let image = FlatImageView::open(&payload).unwrap();
        assert_eq!(image.inline_palette(), None, "{format:?}");
        if format == ColorFormat::RGB565A8 {
            assert_eq!(image.extra(), Some(extra.as_slice()));
        }
    }
}

#[test]
fn public_payload_views_borrow_every_format_without_copying() {
    for format in FORMATS {
        let width = 3;
        let height = 2;
        let stride = format.minimum_stride(width).unwrap() + 1;
        let main_len = usize::try_from(stride * height).unwrap();
        let extra_len = usize::try_from(format.extra_size(width, height, stride).unwrap()).unwrap();
        let main = vec![format.to_u8(); main_len];
        let extra = vec![format.to_u8() ^ 0xff; extra_len];
        let encoded = encode_chunk_image(&ImageChunkInput {
            width,
            height,
            format,
            stride,
            main: &main,
            extra: if extra.is_empty() {
                None
            } else {
                Some(extra.as_slice())
            },
        });
        let reader = Reader::open(&encoded).unwrap();
        let chunk = reader.chunks().next().unwrap();
        let image = chunk
            .image()
            .unwrap()
            .unwrap()
            .raw()
            .unwrap()
            .packed()
            .unwrap();
        let direct = FlatImageView::open_at(chunk.payload(), chunk.payload_offset()).unwrap();
        let relative = FlatImageView::open(chunk.payload()).unwrap();
        let media = MediaPayload::open(chunk.payload()).unwrap();
        let data_offset = media
            .section(MediaSectionKind::DATA)
            .unwrap()
            .descriptor()
            .offset() as usize;

        assert_eq!(image, direct, "{format:?}");
        assert_eq!(image, relative, "{format:?}");
        assert_eq!(image.width(), width, "{format:?}");
        assert_eq!(image.height(), height, "{format:?}");
        assert_eq!(image.stride(), stride, "{format:?}");
        assert_eq!(image.format(), format);
        assert_eq!(image.main(), main, "{format:?}");
        assert_eq!(
            image.main().as_ptr(),
            chunk.payload()[data_offset..].as_ptr(),
            "{format:?}"
        );
        match image.extra() {
            Some(view) => {
                assert_eq!(view, extra, "{format:?}");
                assert_eq!(
                    view.as_ptr(),
                    chunk.payload()[if format.palette_entries().is_some() {
                        media
                            .section(MediaSectionKind::COLOR_TABLE)
                            .unwrap()
                            .descriptor()
                            .offset() as usize
                    } else {
                        data_offset + main_len
                    }..]
                        .as_ptr(),
                    "{format:?}"
                );
            }
            None => assert!(extra.is_empty(), "{format:?}"),
        }
    }
}

#[test]
fn chunk_view_is_type_gated_and_borrows_non_primary_image() {
    let valid = encode_chunk_image(&ImageChunkInput {
        width: 1,
        height: 1,
        format: ColorFormat::A8,
        stride: 1,
        main: &[0x5a],
        extra: None,
    });
    let reader = Reader::open(&valid).unwrap();
    let chunk = reader.chunks().next().unwrap();
    let valid_payload = chunk.payload().to_vec();

    let malformed = [1, 0, 0, 0, 0];
    let mixed = encode_chunks(&[
        (ChunkType::META.raw(), 0, malformed.as_slice()),
        (ChunkType::IMAGE.raw(), 0, valid_payload.as_slice()),
        (ChunkType::IMAGE.raw(), 0, malformed.as_slice()),
    ]);
    let reader = Reader::open(&mixed).unwrap();
    let mut chunks = reader.chunks();
    assert_eq!(chunks.next().unwrap().image(), Ok(None));
    let image_chunk = chunks.next().unwrap();
    let image = first_image(&mixed);
    let data_offset = MediaPayload::open(image_chunk.payload())
        .unwrap()
        .section(MediaSectionKind::DATA)
        .unwrap()
        .descriptor()
        .offset() as usize;
    assert_eq!(image.main(), [0x5a]);
    assert_eq!(
        image.main().as_ptr(),
        mixed[usize::try_from(image_chunk.payload_offset()).unwrap() + data_offset..].as_ptr()
    );
    assert_eq!(
        chunks.next().unwrap().image(),
        Err(crate::image::ImageReadError::Media(
            MediaPayloadError::Truncated {
                needed: MEDIA_HEADER_LEN + 4,
                available: 5
            }
        ))
    );
}

#[test]
fn payload_openers_separate_relative_layout_from_absolute_alignment() {
    let payload = FlatImageAsset::new(1, 1, ColorFormat::A8, 1, Cow::Borrowed(&[0x56]))
        .encode()
        .unwrap();
    let relative = FlatImageView::open(&payload).unwrap();
    let placed = FlatImageView::open_at(&payload, 4).unwrap();
    assert_eq!(relative.main().as_ptr(), placed.main().as_ptr());
    // Tight RAW data has byte alignment; the container adds its own padding.
    assert_eq!(relative, FlatImageView::open_at(&payload, 3).unwrap());
    assert!(FlatImageView::open_at(&payload, u32::MAX).is_err());
}

#[test]
fn payload_openers_reject_every_short_header() {
    let mut bytes = [0; MEDIA_HEADER_LEN + 4];
    bytes[0] = 1;
    for available in 0..bytes.len() {
        let expected = Err(ImagePayloadError::Media(RawImageViewError::Media(
            MediaPayloadError::Truncated {
                needed: bytes.len(),
                available,
            },
        )));
        assert_eq!(FlatImageView::open(&bytes[..available]), expected);
        assert_eq!(
            FlatImageView::open_at(&bytes[..available], u32::MAX),
            expected
        );
    }
}

#[test]
fn chunk_view_stays_within_its_table_record() {
    let encoded = encode_chunk_image(&ImageChunkInput {
        width: 1,
        height: 1,
        format: ColorFormat::A8,
        stride: 1,
        main: &[0x5a],
        extra: None,
    });
    let reader = Reader::open(&encoded).unwrap();
    let payload = reader.chunks().next().unwrap().payload().to_vec();
    let mut bounded = encode_chunks(&[
        (ChunkType::IMAGE.raw(), 0, payload.as_slice()),
        (0xbeef, 0, b"sentinel"),
    ]);
    let table_offset = usize::try_from(read_u32_le(&bounded, 12).unwrap()).unwrap();
    let declared = read_u32_le(&bounded, table_offset + 8).unwrap();
    bounded[table_offset + 8..table_offset + 12].copy_from_slice(&(declared - 1).to_le_bytes());

    let reader = Reader::open(&bounded).unwrap();
    let mut chunks = reader.chunks();
    assert!(matches!(
        chunks.next().unwrap().image(),
        Err(crate::image::ImageReadError::Media(_))
    ));
    assert_eq!(chunks.next().unwrap().payload(), b"sentinel");
}

#[test]
fn borrows_padded_rgb565_main_from_source() {
    let bytes = flat_file(ColorFormat::RGB565, 3, 2, 8);
    let image = Reader::open(&bytes).unwrap().flat_image().unwrap();
    assert_eq!(image.width(), 3);
    assert_eq!(image.height(), 2);
    assert_eq!(image.stride(), 8);
    assert_eq!(image.main().len(), 16);
    assert_eq!(image.main().as_ptr(), bytes[FLAT_HEADER_LEN..].as_ptr());
    assert_eq!(image.extra(), None);
}

#[test]
fn borrows_indexed_palette_after_odd_width_rows() {
    let bytes = flat_file(ColorFormat::I4, 3, 2, 2);
    let image = Reader::open(&bytes).unwrap().flat_image().unwrap();
    assert_eq!(image.main().len(), 4);
    assert_eq!(image.extra().unwrap().len(), 64);
    assert_eq!(
        image.extra().unwrap().as_ptr(),
        bytes[FLAT_HEADER_LEN + 4..].as_ptr()
    );
}

#[test]
fn rgb565a8_uses_padded_main_and_tight_alpha() {
    let bytes = flat_file(ColorFormat::RGB565A8, 3, 2, 8);
    let image = Reader::open(&bytes).unwrap().flat_image().unwrap();
    assert_eq!(image.main().len(), 16);
    assert_eq!(image.extra().unwrap().len(), 6);
}

#[test]
fn rejects_small_stride_unknown_format_and_truncated_planes() {
    let mut small_stride = flat_file(ColorFormat::RGB565, 3, 2, 6);
    small_stride[20..24].copy_from_slice(&5u32.to_le_bytes());
    let checksum = crc32(&small_stride[..24]);
    small_stride[24..28].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(
        Reader::open(&small_stride),
        Err(ReadError::StrideTooSmall {
            minimum: 6,
            actual: 5,
        })
    );

    let mut unknown = flat_file(ColorFormat::RGB565, 1, 1, 2);
    unknown[8] = 0xff;
    let checksum = crc32(&unknown[..24]);
    unknown[24..28].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(
        Reader::open(&unknown),
        Err(ReadError::UnknownColorFormat(0xff))
    );

    for (format, width, height, stride) in [
        (ColorFormat::RGB565, 2, 2, 4),
        (ColorFormat::I4, 3, 2, 2),
        (ColorFormat::RGB565A8, 3, 2, 8),
    ] {
        let mut truncated = flat_file(format, width, height, stride);
        let needed = truncated.len();
        truncated.pop();
        assert_eq!(
            Reader::open(&truncated),
            Err(ReadError::Truncated {
                needed,
                available: needed - 1,
            })
        );
    }
}

#[test]
fn rejects_format_size_overflow_and_chunk_has_no_flat_view() {
    let mut overflow = flat_file(ColorFormat::RGB565, 1, 1, 2);
    overflow[8] = ColorFormat::RGB565A8.to_u8();
    overflow[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    overflow[16..20].copy_from_slice(&2u32.to_le_bytes());
    overflow[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    let checksum = crc32(&overflow[..24]);
    overflow[24..28].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(Reader::open(&overflow), Err(ReadError::SizeOverflow));

    let mut chunk = vec![0; crate::CHUNK_FILE_HEADER_LEN];
    chunk[..4].copy_from_slice(&MAGIC);
    chunk[4] = VERSION_MAJOR;
    chunk[5] = VERSION_MINOR;
    chunk[6] = Layout::Chunk.to_u8();
    chunk[12..16].copy_from_slice(&(crate::CHUNK_FILE_HEADER_LEN as u32).to_le_bytes());
    chunk[16..20].copy_from_slice(&(crate::CHUNK_FILE_HEADER_LEN as u32).to_le_bytes());
    let checksum = crc32(&chunk[..40]);
    chunk[40..44].copy_from_slice(&checksum.to_le_bytes());
    assert_eq!(Reader::open(&chunk).unwrap().flat_image(), None);
}
