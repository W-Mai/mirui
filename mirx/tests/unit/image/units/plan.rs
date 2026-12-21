use super::*;
use crate::{
    coding::CodingId,
    image::{ColorDescription, SampleLayout, UnitGroup},
    media::CodingRecord,
};

fn coding() -> CodingRecord<'static> {
    CodingRecord::new(CodingId::new(19), 1, &[])
}

#[test]
fn odd_joint_edges_keep_source_regions_and_independent_output_alignment() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let group = UnitGroup::builder(surface, coding(), &[1; 6])
        .with_tiles(2, 2)
        .build()
        .unwrap();
    let plan = group
        .get(5)
        .unwrap()
        .memory_plan(
            SurfaceRequirements::new()
                .with_base_alignment(crate::ByteAlignment::new(64).unwrap())
                .with_plane_alignment(crate::ByteAlignment::new(64).unwrap())
                .with_stride_multiple(64),
        )
        .unwrap();
    let y = plan.plane(0).unwrap();
    let uv = plan.plane(1).unwrap();
    assert_eq!(y.source_region(), Region::new(4, 2, 1, 1).unwrap());
    assert_eq!(uv.source_region(), Region::new(2, 1, 1, 1).unwrap());
    assert_eq!(y.memory().stride(), 64);
    assert_eq!(uv.memory().stride(), 64);
    assert_eq!(uv.geometry().bits_per_element(), 16);
    assert_eq!(
        (y.memory().data_offset(), uv.memory().data_offset()),
        (0, 64)
    );
    assert_eq!(plan.byte_len(), 128);
    assert_eq!(plan.base_alignment(), 64);
    #[repr(align(64))]
    struct Buffer([u8; 256]);
    let bytes = Buffer([0; 256]);
    assert_eq!(plan.buffer_requirements().validate(&bytes.0), Ok(()));
    assert!(plan.buffer_requirements().validate(&bytes.0[1..]).is_err());
    assert!(
        plan.buffer_requirements()
            .validate(&bytes.0[..127])
            .is_err()
    );
}

#[test]
fn planar_units_keep_original_indices_without_allocating_absent_planes() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    for (planes, width, height) in [(GroupPlanes::Joint(2), 2, 2), (GroupPlanes::Plane(1), 1, 1)] {
        let group = UnitGroup::builder(surface, coding(), &[1; 6])
            .with_planes(planes)
            .with_tiles(width, height)
            .build()
            .unwrap();
        let plan = group
            .get(5)
            .unwrap()
            .memory_plan(SurfaceRequirements::new())
            .unwrap();
        assert_eq!(plan.plane_count(), 1);
        assert_eq!(plan.byte_len(), 2);
        assert_eq!(plan.plane(0), None);
        let plane = plan.plane(1).unwrap();
        assert_eq!(plane.source_region(), Region::new(2, 1, 1, 1).unwrap());
        assert_eq!(plane.memory().data_offset(), 0);
        let mut planes = plan.planes();
        assert_eq!(planes.len(), 1);
        assert_eq!(planes.next_back(), Some(plane));
        assert_eq!(planes.len(), 0);
        assert_eq!(planes.next(), None);
    }
}

#[test]
fn input_alignment_and_sub_byte_origins_do_not_change_output_rules() {
    let rgba =
        SurfaceDescriptor::new(20, 12, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let unit = UnitGroup::builder(rgba, coding(), &[1])
        .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap()
        .get(0)
        .unwrap();
    let tight = unit.memory_plan(SurfaceRequirements::new()).unwrap();
    assert_eq!(tight.base_alignment(), 1);
    assert_eq!(tight.plane(0).unwrap().memory().stride(), 80);
    let padded = unit
        .memory_plan(
            SurfaceRequirements::new()
                .with_base_alignment(crate::ByteAlignment::new(64).unwrap())
                .with_stride_multiple(64),
        )
        .unwrap();
    assert_eq!(padded.plane(0).unwrap().memory().allocation_width(), 20);
    assert_eq!(padded.plane(0).unwrap().memory().stride(), 128);
    let bits = SurfaceDescriptor::new(9, 2, SampleLayout::A1, ColorDescription::NONE).unwrap();
    let bit_unit = UnitGroup::builder(bits, coding(), &[1; 6])
        .with_tiles(3, 1)
        .build()
        .unwrap()
        .get(1)
        .unwrap();
    let plane = bit_unit
        .memory_plan(SurfaceRequirements::new())
        .unwrap()
        .plane(0)
        .unwrap();
    assert_eq!(plane.source_region().x(), 3);
    assert_eq!(plane.geometry().width(), 3);
    assert_eq!(plane.memory().stride(), 1);
    assert_eq!(
        unit.memory_plan(SurfaceRequirements::new().with_stride_multiple(0)),
        Err(SurfacePlanError::InvalidStrideMultiple)
    );
    let huge = SurfaceDescriptor::new(u32::MAX, 1, SampleLayout::RGBA8888, ColorDescription::SRGB)
        .unwrap();
    assert_eq!(
        UnitGroup::builder(huge, coding(), &[1])
            .build()
            .unwrap()
            .get(0)
            .unwrap()
            .memory_plan(SurfaceRequirements::new()),
        Err(SurfacePlanError::SizeOverflow)
    );
}

#[test]
fn whole_unit_and_surface_plans_share_all_layout_rules() {
    let layouts = (0..=255)
        .filter_map(crate::ColorFormat::from_u8)
        .map(SampleLayout::from_color_format)
        .chain([
            SampleLayout::I420,
            SampleLayout::YV12,
            SampleLayout::NV12,
            SampleLayout::NV21,
            SampleLayout::P010,
            SampleLayout::P016,
        ]);
    for layout in layouts {
        let color = if layout.is_alpha() {
            ColorDescription::NONE
        } else if layout.is_yuv() {
            ColorDescription::BT709_YUV_LIMITED
        } else {
            ColorDescription::SRGB
        };
        let surface = SurfaceDescriptor::new(5, 3, layout, color).unwrap();
        let unit = UnitGroup::builder(surface, coding(), &[1])
            .build()
            .unwrap()
            .get(0)
            .unwrap();
        for requirements in [
            SurfaceRequirements::new(),
            SurfaceRequirements::new()
                .with_plane_alignment(crate::ByteAlignment::new(64).unwrap())
                .with_stride_multiple(64)
                .with_width_multiple(8)
                .with_height_multiple(2),
        ] {
            let complete = surface.memory_plan(requirements).unwrap();
            let unit = unit.memory_plan(requirements).unwrap();
            assert_eq!(unit.buffer_requirements(), complete.buffer_requirements());
            for plane in 0..surface.plane_count() {
                assert_eq!(
                    unit.plane(plane).unwrap().memory(),
                    complete.plane(plane).unwrap()
                );
                assert_eq!(
                    unit.plane(plane).unwrap().geometry(),
                    surface.plane(plane).unwrap()
                );
            }
            assert_eq!(unit.planes().count(), surface.plane_count() as usize);
        }
    }
}
