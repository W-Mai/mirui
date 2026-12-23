use alloc::vec;

use super::*;
use crate::image::{ColorDescription, SampleLayout};

#[test]
fn default_plan_is_tight_and_contiguous() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let plan = surface.memory_plan(SurfaceRequirements::new()).unwrap();
    let planes: alloc::vec::Vec<_> = plan.planes().collect();

    assert_eq!(planes.len(), 2);
    assert_eq!((planes[0].stride(), planes[0].data_offset()), (5, 0));
    assert_eq!((planes[1].stride(), planes[1].data_offset()), (6, 15));
    assert_eq!(plan.byte_len(), 27);
    assert_eq!(plan.base_alignment(), 1);
}

#[test]
fn gpu_plan_rounds_dimensions_stride_and_plane_offsets_independently() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let requirements = SurfaceRequirements::new()
        .with_base_alignment(crate::ByteAlignment::new(64).unwrap())
        .with_plane_alignment(crate::ByteAlignment::new(64).unwrap())
        .with_width_multiple(8)
        .with_height_multiple(2)
        .with_stride_multiple(64);
    let plan = surface.memory_plan(requirements).unwrap();
    let y = plan.plane(0).unwrap();
    let uv = plan.plane(1).unwrap();

    assert_eq!((y.allocation_width(), y.allocation_height()), (8, 4));
    assert_eq!((y.stride(), y.data_offset(), y.byte_len()), (64, 0, 256));
    assert_eq!((uv.allocation_width(), uv.allocation_height()), (8, 2));
    assert_eq!(
        (uv.stride(), uv.data_offset(), uv.byte_len()),
        (64, 256, 128)
    );
    assert_eq!(plan.byte_len(), 384);
    assert_eq!(plan.base_alignment(), 64);
}

#[test]
fn bes_style_rgba_plan_keeps_logical_width_and_rounds_storage_width() {
    let surface =
        SurfaceDescriptor::new(319, 181, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let plan = surface
        .memory_plan(
            SurfaceRequirements::new()
                .with_base_alignment(crate::ByteAlignment::new(64).unwrap())
                .with_plane_alignment(crate::ByteAlignment::new(64).unwrap())
                .with_width_multiple(64)
                .with_stride_multiple(64),
        )
        .unwrap();
    let plane = plan.plane(0).unwrap();

    assert_eq!((surface.width(), surface.height()), (319, 181));
    assert_eq!(plane.allocation_width(), 320);
    assert_eq!(plane.allocation_height(), 181);
    assert_eq!(plane.stride(), 1_280);
    assert_eq!(plane.data_offset(), 0);
    assert_eq!(plan.byte_len(), 231_680);
    assert_eq!(plan.buffer_requirements().base_alignment(), 64);
}

#[test]
fn invalid_requirements_and_overflow_fail_before_a_plan_exists() {
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    assert!(crate::ByteAlignment::new(3).is_err());
    assert_eq!(
        surface.memory_plan(SurfaceRequirements::new().with_width_multiple(0)),
        Err(SurfacePlanError::InvalidWidthMultiple)
    );

    let huge = SurfaceDescriptor::new(u32::MAX, 1, SampleLayout::RGBA8888, ColorDescription::SRGB)
        .unwrap();
    assert_eq!(
        huge.memory_plan(SurfaceRequirements::new()),
        Err(SurfacePlanError::SizeOverflow)
    );

    let exact =
        SurfaceDescriptor::new(u32::MAX, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let plan = exact
        .memory_plan(
            SurfaceRequirements::new()
                .with_width_multiple(3)
                .with_stride_multiple(3),
        )
        .unwrap();
    assert_eq!(plan.byte_len(), u32::MAX);
    assert_eq!(
        exact.memory_plan(SurfaceRequirements::new().with_width_multiple(2)),
        Err(SurfacePlanError::SizeOverflow)
    );
}

#[test]
fn clearing_a_sub_byte_region_preserves_neighbouring_samples() {
    let surface = SurfaceDescriptor::new(9, 1, SampleLayout::A1, ColorDescription::NONE).unwrap();
    let plan = surface.memory_plan(SurfaceRequirements::new()).unwrap();
    let mut output = [0xff; 2];
    plan.clear_region(&mut output, surface.region(3, 0, 3, 1).unwrap());
    assert_eq!(output, [0xe3, 0xff]);
}

#[test]
fn buffer_validation_checks_length_and_real_address() {
    let surface = SurfaceDescriptor::new(8, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let plan = surface
        .memory_plan(
            SurfaceRequirements::new().with_base_alignment(crate::ByteAlignment::new(64).unwrap()),
        )
        .unwrap();
    let requirements = plan.buffer_requirements();
    let storage = vec![0; requirements.byte_len() + 64];
    let base = storage.as_ptr() as usize;
    let aligned_start = (64 - base % 64) % 64;
    let aligned = &storage[aligned_start..aligned_start + requirements.byte_len()];

    assert_eq!(requirements.validate(aligned), Ok(()));
    assert_eq!(
        requirements.validate(&aligned[..aligned.len() - 1]),
        Err(BufferRequirementError::TooSmall {
            needed: requirements.byte_len(),
            available: requirements.byte_len() - 1,
        })
    );
    let unaligned = &storage[aligned_start + 1..];
    assert_eq!(
        requirements.validate(unaligned),
        Err(BufferRequirementError::AddressUnaligned {
            address: unaligned.as_ptr() as usize,
            alignment: 64,
        })
    );

    let empty = SurfaceDescriptor::new(0, 0, SampleLayout::A8, ColorDescription::NONE)
        .unwrap()
        .memory_plan(
            SurfaceRequirements::new().with_base_alignment(crate::ByteAlignment::new(64).unwrap()),
        )
        .unwrap()
        .buffer_requirements();
    assert_eq!(empty.validate(&[]), Ok(()));
}

#[test]
fn clear_region_skips_empty_tall_regions_immediately() {
    let surface =
        SurfaceDescriptor::new(0, u32::MAX, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let plan = surface.memory_plan(SurfaceRequirements::new()).unwrap();
    let region = surface.region(0, 0, 0, u32::MAX).unwrap();
    plan.clear_region(&mut [], region);
}
