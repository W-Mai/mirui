use super::*;

const COLOR_FORMATS: [ColorFormat; 16] = [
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

#[test]
fn scalar_formats_reuse_the_existing_bpp_and_stride_seam() {
    for format in COLOR_FORMATS {
        let layout = SampleLayout::from(format);
        assert_eq!(layout.color_format(), Some(format));
        let primary = layout.plane_geometry(13, 7, 0).unwrap();
        assert_eq!(primary.bits_per_element(), format.bits_per_pixel());
        assert_eq!(primary.minimum_stride(), format.minimum_stride(13));
    }
}

#[test]
fn indexed_layouts_keep_the_color_table_out_of_the_plane_array() {
    assert_eq!(SampleLayout::I1.color_table_entries(), Some(2));
    assert_eq!(SampleLayout::I4.color_table_entries(), Some(16));
    assert_eq!(SampleLayout::I8.color_table_entries(), Some(256));
    assert_eq!(SampleLayout::I8.plane_count(), Some(1));
    assert_eq!(
        SampleLayout::I8.plane_geometry(19, 11, 0).unwrap().role(),
        PlaneRole::INDEX
    );
    assert_eq!(SampleLayout::I8.plane_geometry(19, 11, 1), None);
}

#[test]
fn odd_yuv420_dimensions_round_chroma_up() {
    let i420: alloc::vec::Vec<_> = SampleLayout::I420.planes(5, 3).collect();
    assert_eq!(i420.len(), 3);
    assert_eq!((i420[0].width(), i420[0].height()), (5, 3));
    assert_eq!((i420[1].width(), i420[1].height()), (3, 2));
    assert_eq!(i420[1].role(), PlaneRole::CHROMA_U);
    assert_eq!(i420[2].role(), PlaneRole::CHROMA_V);
    assert_eq!(i420[1].minimum_stride(), Some(3));

    let yv12: alloc::vec::Vec<_> = SampleLayout::YV12.planes(5, 3).collect();
    assert_eq!(yv12[1].role(), PlaneRole::CHROMA_V);
    assert_eq!(yv12[2].role(), PlaneRole::CHROMA_U);
}

#[test]
fn interleaved_chroma_stride_counts_both_components() {
    let nv12 = SampleLayout::NV12.plane_geometry(5, 3, 1).unwrap();
    assert_eq!((nv12.width(), nv12.height()), (3, 2));
    assert_eq!(nv12.bits_per_element(), 16);
    assert_eq!(nv12.minimum_stride(), Some(6));

    let p010 = SampleLayout::P010.plane_geometry(5, 3, 1).unwrap();
    assert_eq!(p010.bits_per_element(), 32);
    assert_eq!(p010.minimum_stride(), Some(12));
}

#[test]
fn rgb565_a8_derives_two_full_resolution_planes() {
    let planes: alloc::vec::Vec<_> = SampleLayout::RGB565_A8.planes(7, 5).collect();
    assert_eq!(planes.len(), 2);
    assert_eq!(planes[0].role(), PlaneRole::PACKED_COLOR);
    assert_eq!(planes[0].minimum_stride(), Some(14));
    assert_eq!(planes[1].role(), PlaneRole::ALPHA);
    assert_eq!(planes[1].minimum_stride(), Some(7));
}

#[test]
fn unknown_layout_has_no_invented_geometry() {
    let unknown = SampleLayout::new(0x8a51);
    assert!(!unknown.is_known());
    assert_eq!(unknown.plane_count(), None);
    assert_eq!(unknown.plane_geometry(20, 10, 0), None);
    assert!(unknown.planes(20, 10).next().is_none());
}
