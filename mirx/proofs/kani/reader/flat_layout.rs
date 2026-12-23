use super::FlatImageLayout;
use crate::ColorFormat;
use crate::header::FLAT_HEADER_LEN;

#[kani::proof]
fn proof_flat_image_layout_from_header_bounded() {
    let pick: u8 = kani::any();
    kani::assume(pick < 5);
    let color_format = match pick {
        0 => ColorFormat::I4.to_u8(),
        1 => ColorFormat::RGB565.to_u8(),
        2 => ColorFormat::RGB565A8.to_u8(),
        3 => ColorFormat::RGBA8888.to_u8(),
        _ => kani::any(),
    };
    let width: u32 = kani::any();
    let height: u32 = kani::any();
    let stride: u32 = kani::any();
    kani::assume(width <= 256 && height <= 256 && stride <= 1024);

    if let Ok(layout) = FlatImageLayout::from_parts(color_format, width, height, stride) {
        let min_stride = layout.format().minimum_stride(layout.width()).unwrap();
        assert!(layout.stride() >= min_stride);
        let main = layout.main_range();
        assert_eq!(main.start, FLAT_HEADER_LEN);
        assert!(main.end <= layout.logical_len());
        match layout.extra_range() {
            Some(extra) => {
                assert_eq!(extra.start, main.end);
                assert_eq!(extra.end, layout.logical_len());
                assert!(extra.start < extra.end);
            }
            None => {
                assert_eq!(main.end, layout.logical_len());
            }
        }
    }
}
