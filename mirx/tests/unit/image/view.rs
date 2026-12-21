use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::image::{ColorDescription, PLANE_RECORD_LEN, PlaneMemoryFlags, SURFACE_RECORD_LEN};
use crate::media::{
    MEDIA_CRC_LEN, MEDIA_HEADER_LEN, MEDIA_SECTION_LEN, MEDIA_VERSION, MediaSectionFlags,
};
use crate::wire::{write_u16_le, write_u32_le};

fn surface_record(surface: SurfaceDescriptor) -> [u8; SURFACE_RECORD_LEN] {
    surface.encode_record()
}

fn plane_record(
    plane: PlaneGeometry,
    offset: u32,
    alignment: u32,
    allocation_width: u32,
    allocation_height: u32,
    stride: u32,
) -> [u8; PLANE_RECORD_LEN] {
    let memory = PlaneMemoryLayout::builder(plane)
        .with_allocation_extent(allocation_width, allocation_height)
        .with_stride(stride)
        .with_data_offset(offset)
        .with_alignment(crate::ByteAlignment::new(alignment).unwrap())
        .with_flags(PlaneMemoryFlags::from_bits_retain(0xa500))
        .build()
        .unwrap();
    memory.encode_record()
}

fn payload(
    surface: &[u8],
    planes: Option<&[u8]>,
    color_table: Option<&[u8]>,
    data: &[u8],
    alignment_log2: u8,
) -> Vec<u8> {
    let section_count = 2 + usize::from(planes.is_some()) + usize::from(color_table.is_some());
    let directory_end = MEDIA_HEADER_LEN + section_count * MEDIA_SECTION_LEN;
    let alignment = 1usize << alignment_log2;
    let mut bodies: Vec<(MediaSectionKind, usize, &[u8])> = Vec::new();
    let mut cursor = directory_end;
    bodies.push((MediaSectionKind::SURFACE, cursor, surface));
    cursor += surface.len();
    if let Some(planes) = planes {
        bodies.push((MediaSectionKind::PLANES, cursor, planes));
        cursor += planes.len();
    }
    if let Some(color_table) = color_table {
        bodies.push((MediaSectionKind::COLOR_TABLE, cursor, color_table));
        cursor += color_table.len();
    }
    cursor = cursor.div_ceil(alignment) * alignment;
    bodies.push((MediaSectionKind::DATA, cursor, data));
    cursor += data.len();

    let mut out = vec![0; cursor + MEDIA_CRC_LEN];
    out[0] = MEDIA_VERSION;
    write_u16_le(&mut out, 2, section_count as u16);

    for (index, (kind, offset, bytes)) in bodies.into_iter().enumerate() {
        let entry = MEDIA_HEADER_LEN + index * MEDIA_SECTION_LEN;
        write_u16_le(&mut out, entry, kind.raw());
        write_u16_le(&mut out, entry + 2, MediaSectionFlags::REQUIRED.bits());
        write_u32_le(&mut out, entry + 4, offset as u32);
        write_u32_le(&mut out, entry + 8, bytes.len() as u32);
        out[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    reseal(&mut out);
    out
}

fn reseal(bytes: &mut [u8]) {
    crate::media::refresh_checksums(bytes);
}

#[test]
fn tight_nv12_omits_plane_records_and_borrows_two_planes() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let surface_bytes = surface_record(surface);
    let data: Vec<u8> = (0..27).collect();
    let bytes = payload(&surface_bytes, None, None, &data, 0);
    let image = RawImageView::open(&bytes).unwrap();

    assert_eq!(image.surface(), surface);
    assert_eq!(image.plane_count(), 2);
    let y = image.plane(0).unwrap();
    let uv = image.plane(1).unwrap();
    assert_eq!(y.bytes(), &data[..15]);
    assert_eq!(uv.bytes(), &data[15..]);
    assert_eq!(uv.geometry().width(), 3);
    assert_eq!(uv.memory().stride(), 6);
    assert_eq!(
        y.bytes().as_ptr(),
        image
            .media()
            .section(MediaSectionKind::DATA)
            .unwrap()
            .bytes()
            .as_ptr()
    );
}

#[test]
fn indexed_image_requires_and_borrows_exact_color_table() {
    let surface = SurfaceDescriptor::new(5, 3, SampleLayout::I4, ColorDescription::SRGB).unwrap();
    let surface_bytes = surface_record(surface);
    let colors = [0x44; 64];
    let data = [0x12; 9];
    let bytes = payload(&surface_bytes, None, Some(&colors), &data, 0);
    let image = RawImageView::open(&bytes).unwrap();
    let table = image.color_table().unwrap();
    assert_eq!(table.len(), 16);
    assert_eq!(
        table.as_bytes().as_ptr(),
        image
            .media()
            .section(MediaSectionKind::COLOR_TABLE)
            .unwrap()
            .bytes()
            .as_ptr()
    );

    let missing = payload(&surface_bytes, None, None, &data, 0);
    assert_eq!(
        RawImageView::open(&missing),
        Err(RawImageViewError::MissingColorTable)
    );
}

#[test]
fn explicit_gpu_plane_retains_padding_stride_and_alignment() {
    let surface =
        SurfaceDescriptor::new(319, 181, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let surface_bytes = surface_record(surface);
    let record = plane_record(surface.plane(0).unwrap(), 0, 64, 320, 192, 1_280);
    let data = vec![0; 245_760];
    let bytes = payload(&surface_bytes, Some(&record), None, &data, 6);
    let image = RawImageView::open_at(&bytes, 0).unwrap();
    let plane = image.plane(0).unwrap();
    assert_eq!(plane.memory().allocation_width(), 320);
    assert_eq!(plane.memory().allocation_height(), 192);
    assert_eq!(plane.memory().stride(), 1_280);
    assert_eq!(plane.memory().required_alignment(), 64);
    let metadata =
        RawImageLayout::new(surface, Some(&record), data.len() as u32, Some(64)).unwrap();
    assert_eq!(metadata.plane(0), Some(plane.memory()));
    assert!(matches!(
        RawImageLayout::new(surface, Some(&record), data.len() as u32, Some(65)),
        Err(RawImageViewError::PlaneFileAddressUnaligned { .. })
    ));
    for len in 0..record.len() {
        assert!(matches!(
            RawImageLayout::new(surface, Some(&record[..len]), data.len() as u32, None),
            Err(RawImageViewError::SectionSizeMismatch { .. })
        ));
    }
}

#[test]
fn explicit_planes_reject_overlap_and_out_of_bounds() {
    let surface =
        SurfaceDescriptor::new(4, 4, SampleLayout::RGB565_A8, ColorDescription::SRGB).unwrap();
    let surface_bytes = surface_record(surface);
    let first = plane_record(surface.plane(0).unwrap(), 0, 1, 4, 4, 8);
    let overlapping = plane_record(surface.plane(1).unwrap(), 16, 1, 4, 4, 4);
    let mut records = Vec::from(first);
    records.extend_from_slice(&overlapping);
    let data = [0; 48];
    let bytes = payload(&surface_bytes, Some(&records), None, &data, 0);
    assert_eq!(
        RawImageView::open(&bytes),
        Err(RawImageViewError::PlaneRangesOverlap {
            previous: 0,
            next: 1
        })
    );

    let outside = plane_record(surface.plane(1).unwrap(), 48, 1, 4, 4, 4);
    records[PLANE_RECORD_LEN..].copy_from_slice(&outside);
    let bytes = payload(&surface_bytes, Some(&records), None, &data, 0);
    assert_eq!(
        RawImageView::open(&bytes),
        Err(RawImageViewError::PlaneDataOutOfBounds {
            index: 1,
            offset: 48,
            size: 16,
            data_size: 48,
        })
    );
}

#[test]
fn relative_open_does_not_claim_file_alignment() {
    let surface = SurfaceDescriptor::new(16, 4, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let surface_bytes = surface_record(surface);
    let record = plane_record(surface.plane(0).unwrap(), 0, 64, 16, 4, 16);
    let data = [0; 64];
    let bytes = payload(&surface_bytes, Some(&record), None, &data, 6);
    assert!(RawImageView::open(&bytes).is_ok());
    assert!(matches!(
        RawImageView::open_at(&bytes, 4),
        Err(RawImageViewError::PlaneFileAddressUnaligned { .. })
    ));
}

#[test]
fn canonical_data_size_must_match_every_derived_plane() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::I420,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let surface_bytes = surface_record(surface);
    let short = [0; 26];
    let bytes = payload(&surface_bytes, None, None, &short, 0);
    assert_eq!(
        RawImageView::open(&bytes),
        Err(RawImageViewError::PlaneDataOutOfBounds {
            index: 2,
            offset: 21,
            size: 6,
            data_size: 26,
        })
    );

    let long = [0; 28];
    let bytes = payload(&surface_bytes, None, None, &long, 0);
    assert_eq!(
        RawImageView::open(&bytes),
        Err(RawImageViewError::CanonicalDataSizeMismatch {
            expected: 27,
            actual: 28,
        })
    );
}

#[test]
fn section_cardinality_coding_and_required_flags_are_strict() {
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let surface_bytes = surface_record(surface);
    let mut bytes = payload(&surface_bytes, None, None, &[0], 0);

    write_u16_le(
        &mut bytes,
        MEDIA_HEADER_LEN,
        MediaSectionKind::CODINGS.raw(),
    );
    reseal(&mut bytes);
    assert_eq!(
        RawImageView::open(&bytes),
        Err(RawImageViewError::UnexpectedSection(
            MediaSectionKind::CODINGS
        ))
    );

    write_u16_le(
        &mut bytes,
        MEDIA_HEADER_LEN,
        MediaSectionKind::SURFACE.raw(),
    );
    write_u16_le(&mut bytes, MEDIA_HEADER_LEN + 2, 0);
    reseal(&mut bytes);
    assert_eq!(
        RawImageView::open(&bytes),
        Err(RawImageViewError::SectionMustBeRequired(
            MediaSectionKind::SURFACE
        ))
    );
}
