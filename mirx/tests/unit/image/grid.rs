use super::*;
use crate::image::{ColorDescription, SampleLayout};
use alloc::vec;

#[test]
fn joint_yuv_tiles_partition_each_plane_exactly_once() {
    for layout in [
        SampleLayout::I420,
        SampleLayout::YV12,
        SampleLayout::NV12,
        SampleLayout::NV21,
        SampleLayout::P010,
        SampleLayout::P016,
    ] {
        for width in 0..10 {
            for height in 0..10 {
                let surface = SurfaceDescriptor::new(
                    width,
                    height,
                    layout,
                    ColorDescription::BT709_YUV_LIMITED,
                )
                .unwrap();
                let grid = surface.tile_grid(4, 2).unwrap();
                for plane_index in 0..surface.plane_count() {
                    let plane = surface.plane(plane_index).unwrap();
                    let mut visits = vec![0; (plane.width() * plane.height()) as usize];
                    for region in grid.iter() {
                        let projected = region.for_plane(surface, plane_index).unwrap();
                        assert!(projected.right() <= plane.width());
                        assert!(projected.bottom() <= plane.height());
                        for y in projected.y()..projected.bottom() {
                            for x in projected.x()..projected.right() {
                                visits[(y * plane.width() + x) as usize] += 1;
                            }
                        }
                    }
                    assert!(visits.iter().all(|&count| count == 1));
                }
            }
        }
    }
}

#[test]
fn odd_outer_edges_are_allowed_but_interior_chroma_splits_are_not() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    for size in [(1, 2), (3, 2), (2, 1)] {
        assert!(matches!(
            surface.tile_grid(size.0, size.1),
            Err(TileGridError::UnalignedPlaneBoundary { .. })
        ));
    }
    let grid = surface.tile_grid(4, 2).unwrap();
    assert_eq!(grid.len(), 4);
    let edge = grid.get(3).unwrap();
    assert_eq!(edge, Region::new(4, 2, 1, 1).unwrap());
    assert_eq!(edge.for_plane(surface, 1), Region::new(2, 1, 1, 1));
    assert_eq!(surface.tile_grid(5, 3).unwrap().len(), 1);
    assert_eq!(
        surface.tile_grid(99, 99).unwrap().get(0),
        Some(surface.region(0, 0, 5, 3).unwrap())
    );
    assert!(
        surface
            .region(1, 0, 2, 2)
            .unwrap()
            .for_plane(surface, 1)
            .is_err()
    );
    assert!(
        surface
            .region(0, 0, 3, 2)
            .unwrap()
            .for_plane(surface, 1)
            .is_err()
    );
    assert_eq!(
        edge.for_plane(surface, 2),
        Err(RegionError::InvalidPlane(2))
    );
    assert_eq!(surface.region(4, 2, 2, 1), Err(RegionError::OutOfBounds));
}

#[test]
fn sub_byte_regions_remain_exact_sample_coordinates() {
    for layout in [
        SampleLayout::I1,
        SampleLayout::I2,
        SampleLayout::I4,
        SampleLayout::A1,
        SampleLayout::A2,
        SampleLayout::A4,
    ] {
        let color = if layout.is_alpha() {
            ColorDescription::NONE
        } else {
            ColorDescription::SRGB
        };
        let surface = SurfaceDescriptor::new(9, 3, layout, color).unwrap();
        let region = surface.region(1, 1, 3, 1).unwrap();
        assert_eq!(region.for_plane(surface, 0), Ok(region));
        assert_eq!(surface.tile_grid(3, 1).unwrap().len(), 9);
    }
}

#[test]
fn coordinate_extremes_and_empty_grids_do_not_wrap_or_iterate() {
    assert_eq!(
        Region::new(u32::MAX, 0, 1, 1),
        Err(RegionError::CoordinateOverflow)
    );
    assert_eq!(
        Region::new(0, u32::MAX, 1, 1),
        Err(RegionError::CoordinateOverflow)
    );
    assert_eq!(TileGrid::new(1, 1, 0, 1), Err(TileGridError::EmptyTile));
    assert_eq!(
        TileGrid::new(u32::MAX, 2, 1, 1),
        Err(TileGridError::TooManyTiles)
    );
    let empty = TileGrid::new(0, u32::MAX, 1, 1).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.get(0), None);
    assert_eq!(empty.iter().next(), None);
    let huge = TileGrid::new(u32::MAX, 1, 1, 1).unwrap();
    assert_eq!(huge.iter().count(), u32::MAX as usize);
    assert_eq!(huge.iter().last(), huge.get(huge.len() - 1));
    assert_eq!(
        huge.iter().nth(u32::MAX as usize - 1),
        Region::new(u32::MAX - 1, 0, 1, 1).ok()
    );
    assert_eq!(huge.iter().next_back(), huge.get(huge.len() - 1));
    assert_eq!(huge.iter().nth_back(u32::MAX as usize - 1), huge.get(0));
    let mut exhausted = huge.iter();
    assert_eq!(exhausted.nth(usize::MAX), None);
    assert_eq!(exhausted.next_back(), None);
    assert_eq!(exhausted.len(), 0);
    assert_eq!(huge.get(usize::MAX), None);
    let full = TileGrid::new(u32::MAX, u32::MAX, u32::MAX, u32::MAX).unwrap();
    assert_eq!(full.len(), 1);
    assert_eq!(full.get(0).unwrap().right(), u32::MAX);
}
