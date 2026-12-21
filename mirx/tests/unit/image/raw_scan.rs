use super::*;
use crate::image::{
    ColorDescription, RawImageAsset, RawImageView, SampleLayout, SurfaceDescriptor,
    SurfaceRequirements,
};
use alloc::{vec, vec::Vec};

#[test]
fn metadata_windows_match_static_plane_and_color_table_validation() {
    for layout in [
        SampleLayout::RGBA8888,
        SampleLayout::I420,
        SampleLayout::I1,
        SampleLayout::I2,
        SampleLayout::I4,
        SampleLayout::I8,
    ] {
        let color = if layout == SampleLayout::I420 {
            ColorDescription::BT709_YUV_LIMITED
        } else {
            ColorDescription::SRGB
        };
        let surface = SurfaceDescriptor::new(5, 3, layout, color).unwrap();
        let plan = surface
            .memory_plan(SurfaceRequirements::new().with_stride_multiple(8))
            .unwrap();
        let memory: Vec<_> = plan.planes().collect();
        let data: Vec<_> = memory
            .iter()
            .map(|plane| vec![0; plane.byte_len() as usize])
            .collect();
        let planes: Vec<_> = data.iter().map(Vec::as_slice).collect();
        let asset = RawImageAsset::new(surface, &planes).with_memory_layouts(&memory);
        let colors = [0x53; 1024];
        let asset = if let Some(entries) = layout.color_table_entries() {
            asset.with_color_table(&colors[..entries as usize * 4])
        } else {
            asset
        };
        let payload = asset.encode().unwrap();
        let expected = RawImageView::open_at(&payload, 0).unwrap();
        for count in [1, 7, 32] {
            let media = MediaLayout::parse(&payload[..8], payload.len()).unwrap();
            let mut scan = RawImageScan::new(media, 0);
            assert!(scan.finish().is_err());
            while let Some(range) = scan.read_range() {
                assert_eq!(scan.color_table_range(), None);
                scan.accept(&payload[range.start..range.start + range.len().min(count)])
                    .unwrap();
            }
            let actual = scan.finish().unwrap();
            assert_eq!(
                scan.color_table_range().map(|range| &payload[range]),
                expected.color_table().map(|table| table.as_bytes())
            );
            assert_eq!(actual.surface(), surface);
            for plane in 0..surface.plane_count() {
                assert_eq!(
                    actual.plane(plane),
                    Some(expected.plane(plane).unwrap().memory())
                );
            }
        }
    }
}
