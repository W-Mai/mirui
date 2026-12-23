use super::RawImageLayout;
use crate::image::{ColorDescription, SampleLayout, SurfaceDescriptor};

#[kani::proof]
#[kani::unwind(3)]
fn proof_raw_image_layout_data_offset_overflow_and_bounds() {
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let data_len: u32 = kani::any();
    let has_offset: bool = kani::any();
    let data_offset: u32 = kani::any();
    let file_offset = if has_offset { Some(data_offset) } else { None };

    if let Ok(layout) = RawImageLayout::new(surface, None, data_len, file_offset) {
        if let Some(off) = file_offset {
            assert!(off.checked_add(data_len).is_some());
        }
        let plane = layout.plane(0).unwrap();
        assert_eq!(plane.data_end(), data_len);
        assert_eq!(data_len, 4);
    }
}
