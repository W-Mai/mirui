use super::SurfaceRequirements;
use crate::ByteAlignment;
use crate::image::{ColorDescription, SampleLayout, SurfaceDescriptor};

#[kani::proof]
#[kani::unwind(2)]
fn proof_clear_region_empty_tall_zero_spin() {
    let height: u32 = kani::any();
    let surface =
        SurfaceDescriptor::new(0, height, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let plan = surface.memory_plan(SurfaceRequirements::new()).unwrap();
    let region = surface.region(0, 0, 0, height).unwrap();
    plan.clear_region(&mut [], region);
}

fn check_memory_plan(layout: SampleLayout, color: ColorDescription) {
    let width: u32 = kani::any();
    let height: u32 = kani::any();
    kani::assume(width <= 16 && height <= 16);
    let align = if kani::any() {
        ByteAlignment::B1
    } else {
        ByteAlignment::B64
    };

    let surface = SurfaceDescriptor::new(width, height, layout, color).unwrap();
    let reqs = SurfaceRequirements::new()
        .with_base_alignment(align)
        .with_plane_alignment(align);
    let plan = surface.memory_plan(reqs).unwrap();

    let mut prev_end = 0u32;
    let total = plan.buffer_requirements().byte_len();
    for p in 0..surface.plane_count() {
        let mem = plan.plane(p).unwrap();
        assert!(mem.data_offset() >= prev_end);
        assert_eq!(mem.data_offset() % align.get(), 0);
        assert!((mem.data_end() as usize) <= total);
        prev_end = mem.data_end();
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_surface_memory_plan_sub_byte_a1() {
    check_memory_plan(SampleLayout::A1, ColorDescription::NONE);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_surface_memory_plan_planar_nv12() {
    check_memory_plan(SampleLayout::NV12, ColorDescription::BT709_YUV_LIMITED);
}
