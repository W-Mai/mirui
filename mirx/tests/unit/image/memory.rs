use super::*;
use crate::image::ColorDescription;
use crate::image::{SampleLayout, SurfaceDescriptor};

fn rgba_plane(width: u32, height: u32) -> PlaneGeometry {
    SampleLayout::RGBA8888
        .plane_geometry(width, height, 0)
        .unwrap()
}

#[test]
fn tight_layout_uses_the_shared_minimum_stride() {
    let plane = rgba_plane(13, 7);
    let memory = PlaneMemoryLayout::tight(plane).unwrap();
    assert_eq!(memory.allocation_width(), 13);
    assert_eq!(memory.allocation_height(), 7);
    assert_eq!(memory.stride(), 52);
    assert_eq!(memory.byte_len(), 364);
    assert_eq!(memory.data_range(), 0..364);
    assert_eq!(memory.required_alignment(), 1);
}

#[test]
fn padded_gpu_layout_keeps_logical_and_allocation_geometry_separate() {
    let surface =
        SurfaceDescriptor::new(319, 181, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let memory = PlaneMemoryLayout::builder(surface.plane(0).unwrap())
        .with_allocation_extent(320, 192)
        .with_stride(1_280)
        .with_data_offset(64)
        .with_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();

    assert_eq!((surface.width(), surface.height()), (319, 181));
    assert_eq!(
        (memory.allocation_width(), memory.allocation_height()),
        (320, 192)
    );
    assert_eq!(memory.stride(), 1_280);
    assert_eq!(memory.data_range(), 64..245_824);
    assert!(memory.file_address_is_aligned(128));
    assert!(!memory.file_address_is_aligned(132));
}

#[test]
fn builder_rejects_every_invalid_physical_constraint() {
    let plane = rgba_plane(319, 181);
    assert_eq!(
        PlaneMemoryLayout::builder(plane)
            .with_allocation_width(318)
            .build(),
        Err(PlaneMemoryError::AllocationWidthTooSmall {
            minimum: 319,
            actual: 318,
        })
    );
    assert_eq!(
        PlaneMemoryLayout::builder(plane)
            .with_allocation_height(180)
            .build(),
        Err(PlaneMemoryError::AllocationHeightTooSmall {
            minimum: 181,
            actual: 180,
        })
    );
    assert_eq!(
        PlaneMemoryLayout::builder(plane).with_stride(1_275).build(),
        Err(PlaneMemoryError::StrideTooSmall {
            minimum: 1_276,
            actual: 1_275,
        })
    );
    assert!(crate::ByteAlignment::new(48).is_err());
    assert_eq!(
        PlaneMemoryLayout::builder(plane)
            .with_alignment(crate::ByteAlignment::new(64).unwrap())
            .with_data_offset(32)
            .build(),
        Err(PlaneMemoryError::DataOffsetUnaligned {
            offset: 32,
            alignment: crate::ByteAlignment::new(64).unwrap(),
        })
    );
}

#[test]
fn overflow_is_rejected_before_a_layout_exists() {
    let plane = SampleLayout::P016
        .plane_geometry(u32::MAX, u32::MAX, 1)
        .unwrap();
    assert_eq!(
        PlaneMemoryLayout::builder(plane).build(),
        Err(PlaneMemoryError::SizeOverflow)
    );
}

#[test]
fn record_round_trip_preserves_only_physical_fields() {
    let plane = SampleLayout::P010.plane_geometry(319, 181, 1).unwrap();
    let memory = PlaneMemoryLayout::builder(plane)
        .with_allocation_extent(160, 96)
        .with_stride(640)
        .with_data_offset(1_280)
        .with_alignment(crate::ByteAlignment::new(256).unwrap())
        .with_flags(PlaneMemoryFlags::from_bits_retain(0xa501))
        .build()
        .unwrap();
    let bytes = memory.encode_record();
    assert_eq!(PlaneMemoryLayout::from_record(plane, &bytes), Ok(memory));
    assert_eq!(&bytes[19..], &[0; 5]);
}

#[test]
fn record_boundaries_and_reserved_bytes_are_checked() {
    let plane = rgba_plane(2, 2);
    let memory = PlaneMemoryLayout::tight(plane).unwrap();
    let bytes = memory.encode_record();

    for available in 0..PLANE_RECORD_LEN {
        assert_eq!(
            PlaneMemoryLayout::from_record(plane, &bytes[..available]),
            Err(PlaneMemoryRecordError::Truncated {
                needed: PLANE_RECORD_LEN,
                available,
            })
        );
    }
    for offset in 19..PLANE_RECORD_LEN {
        let mut reserved = bytes;
        reserved[offset] = 1;
        assert_eq!(
            PlaneMemoryLayout::from_record(plane, &reserved),
            Err(PlaneMemoryRecordError::ReservedNonZero { offset })
        );
    }
}

#[test]
fn file_and_runtime_alignment_are_independent() {
    #[repr(align(64))]
    struct Aligned([u8; 128]);

    let plane = SampleLayout::A8.plane_geometry(16, 4, 0).unwrap();
    let memory = PlaneMemoryLayout::builder(plane)
        .with_stride(16)
        .with_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    let aligned = Aligned([0; 128]);
    assert!(memory.runtime_address_is_aligned(&aligned.0));
    assert!(!memory.runtime_address_is_aligned(&aligned.0[1..]));
    assert!(memory.file_address_is_aligned(0));
    assert!(!memory.file_address_is_aligned(1));
    assert_eq!(memory.bytes(&aligned.0).map(<[u8]>::len), Some(64));
}
