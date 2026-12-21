use alloc::vec;

use super::*;
use crate::image::{ColorDescription, RawImageView, SampleLayout};

#[test]
fn canonical_encoding_omits_explicit_default_plane_records() {
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let pixels = [1, 2, 3, 4];
    let planes: &[&[u8]] = &[&pixels];
    let layouts = [PlaneMemoryLayout::tight(surface.plane(0).unwrap()).unwrap()];
    let tight = RawImageAsset::new(surface, planes).encode().unwrap();
    let explicit = RawImageAsset::new(surface, planes)
        .with_memory_layouts(&layouts)
        .encode()
        .unwrap();
    assert_eq!(tight, explicit);
    assert!(
        RawImageView::open(&explicit)
            .unwrap()
            .media()
            .section(MediaSectionKind::PLANES)
            .is_none()
    );
}

#[test]
fn comparison_and_encoding_share_every_canonical_byte() {
    let surface = SurfaceDescriptor::new(3, 2, SampleLayout::I4, ColorDescription::SRGB).unwrap();
    let pixels = [0x12; 8];
    let planes: &[&[u8]] = &[&pixels];
    let layouts = [PlaneMemoryLayout::builder(surface.plane(0).unwrap())
        .with_stride(4)
        .with_data_offset(64)
        .with_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap()];
    let palette = [0x5a; 64];
    let view = RawImageAsset::new(surface, planes)
        .with_memory_layouts(&layouts)
        .with_color_table(&palette)
        .view()
        .unwrap();
    let mut encoded = view.encode().unwrap();
    assert!(view.matches_payload(&encoded).unwrap());
    for index in 0..encoded.len() {
        encoded[index] ^= 1;
        assert!(!view.matches_payload(&encoded).unwrap(), "byte {index}");
        encoded[index] ^= 1;
    }
    assert!(!view.matches_payload(&encoded[..encoded.len() - 1]).unwrap());
    encoded.push(0);
    assert!(!view.matches_payload(&encoded).unwrap());
}

#[test]
fn tight_nv12_round_trips_without_a_planes_section() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let y = [0x10; 15];
    let uv = [0x80; 12];
    let planes: &[&[u8]] = &[&y, &uv];
    let asset = RawImageAsset::new(surface, planes);
    let bytes = asset.encode().unwrap();
    assert_eq!(asset.encoded_len(), Ok(bytes.len()));

    let image = RawImageView::open(&bytes).unwrap();
    assert!(image.media().section(MediaSectionKind::PLANES).is_none());
    assert_eq!(image.plane(0).unwrap().bytes(), y);
    assert_eq!(image.plane(1).unwrap().bytes(), uv);
}

#[test]
fn indexed_asset_round_trips_its_separate_color_table() {
    let surface = SurfaceDescriptor::new(3, 2, SampleLayout::I4, ColorDescription::SRGB).unwrap();
    let indices = [0x12, 0x30, 0x45, 0x60];
    let planes: &[&[u8]] = &[&indices];
    let colors = [0xa5; 64];
    let bytes = RawImageAsset::new(surface, planes)
        .with_color_table(&colors)
        .encode()
        .unwrap();
    let image = RawImageView::open(&bytes).unwrap();
    assert_eq!(image.color_table().unwrap().as_bytes(), colors);
    assert_eq!(image.plane(0).unwrap().bytes(), indices);
}

#[test]
fn explicit_padding_is_zeroed_and_plane_records_round_trip() {
    let surface =
        SurfaceDescriptor::new(3, 2, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let plane = surface.plane(0).unwrap();
    let memory = PlaneMemoryLayout::builder(plane)
        .with_allocation_extent(4, 2)
        .with_stride(16)
        .with_data_offset(64)
        .with_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    let pixels = [0x5a; 32];
    let planes: &[&[u8]] = &[&pixels];
    let memory_layouts = [memory];
    let bytes = RawImageAsset::new(surface, planes)
        .with_memory_layouts(&memory_layouts)
        .encode()
        .unwrap();
    let image = RawImageView::open(&bytes).unwrap();
    assert!(image.media().section(MediaSectionKind::PLANES).is_some());
    assert_eq!(image.plane(0).unwrap().memory(), memory);
    assert_eq!(image.plane(0).unwrap().bytes(), pixels);
    let data = image
        .media()
        .section(MediaSectionKind::DATA)
        .unwrap()
        .bytes();
    assert_eq!(&data[..64], &[0; 64]);
}

#[test]
fn validation_precedes_capacity_and_preserves_output() {
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let short_plane = [0; 3];
    let short_planes: &[&[u8]] = &[&short_plane];
    let invalid = RawImageAsset::new(surface, short_planes);
    let mut out = [0xa5; 16];
    assert_eq!(
        invalid.encode_into(&mut out),
        Err(ImageEncodeError::PlaneLengthMismatch {
            index: 0,
            expected: 4,
            actual: 3,
        })
    );
    assert_eq!(out, [0xa5; 16]);

    let pixels = [0; 4];
    let planes: &[&[u8]] = &[&pixels];
    let valid = RawImageAsset::new(surface, planes);
    let needed = valid.encoded_len().unwrap();
    assert_eq!(
        valid.encode_into(&mut out),
        Err(ImageEncodeError::BufferTooSmall {
            needed,
            available: out.len(),
        })
    );
    assert_eq!(out, [0xa5; 16]);
}

#[test]
fn plane_and_color_table_cardinality_are_exact() {
    let indexed = SurfaceDescriptor::new(1, 1, SampleLayout::I1, ColorDescription::SRGB).unwrap();
    let pixel = [0; 1];
    let planes: &[&[u8]] = &[&pixel];
    assert_eq!(
        RawImageAsset::new(indexed, planes).encoded_len(),
        Err(ImageEncodeError::MissingColorTable)
    );
    assert_eq!(
        RawImageAsset::new(indexed, planes)
            .with_color_table(&[0; 7])
            .encoded_len(),
        Err(ImageEncodeError::ColorTableLengthMismatch {
            expected: 8,
            actual: 7,
        })
    );

    let rgb = SurfaceDescriptor::new(1, 1, SampleLayout::RGB565, ColorDescription::SRGB).unwrap();
    let none: &[&[u8]] = &[];
    assert_eq!(
        RawImageAsset::new(rgb, none).encoded_len(),
        Err(ImageEncodeError::PlaneCountMismatch {
            expected: 1,
            actual: 0,
        })
    );
}

#[test]
fn invalid_explicit_layout_is_rechecked_against_the_surface() {
    let small = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let large = SurfaceDescriptor::new(4, 4, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let memory = PlaneMemoryLayout::tight(small.plane(0).unwrap()).unwrap();
    let pixels = [0; 4];
    let planes: &[&[u8]] = &[&pixels];
    assert_eq!(
        RawImageAsset::new(large, planes)
            .with_memory_layouts(&[memory])
            .encoded_len(),
        Err(ImageEncodeError::InvalidPlaneLayout {
            index: 0,
            error: PlaneMemoryError::AllocationWidthTooSmall {
                minimum: 4,
                actual: 2,
            },
        })
    );
}

#[test]
fn exact_buffer_encoding_preserves_suffix() {
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let pixel = [0x7f];
    let planes: &[&[u8]] = &[&pixel];
    let asset = RawImageAsset::new(surface, planes);
    let needed = asset.encoded_len().unwrap();
    let mut out = vec![0xa5; needed + 9];
    assert_eq!(asset.encode_into(&mut out), Ok(needed));
    assert_eq!(&out[needed..], &[0xa5; 9]);
    assert_eq!(
        RawImageView::open(&out[..needed])
            .unwrap()
            .plane(0)
            .unwrap()
            .bytes(),
        pixel
    );
}
