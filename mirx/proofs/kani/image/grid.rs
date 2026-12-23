use super::{Region, TileGrid};

#[kani::proof]
fn proof_region_intersection_laws() {
    let Ok(a) = Region::new(kani::any(), kani::any(), kani::any(), kani::any()) else {
        return;
    };
    let Ok(b) = Region::new(kani::any(), kani::any(), kani::any(), kani::any()) else {
        return;
    };

    assert_eq!(a.intersects(b), b.intersects(a));
    assert_eq!(a.intersection(b), b.intersection(a));
    if let Some(inter) = a.intersection(b) {
        assert!(!inter.is_empty());
        assert!(inter.x() >= a.x() && inter.x() >= b.x());
        assert!(inter.y() >= a.y() && inter.y() >= b.y());
        assert!(inter.right() <= a.right() && inter.right() <= b.right());
        assert!(inter.bottom() <= a.bottom() && inter.bottom() <= b.bottom());
    }
}

#[kani::proof]
fn proof_tile_grid_disjoint_and_bounded() {
    let width: u32 = kani::any();
    let height: u32 = kani::any();
    let tile_width: u32 = kani::any();
    let tile_height: u32 = kani::any();
    kani::assume(width <= 16 && height <= 16);
    kani::assume(tile_width <= 8 && tile_height <= 8);

    let Ok(grid) = TileGrid::new(width, height, tile_width, tile_height) else {
        return;
    };
    if grid.is_empty() {
        assert!(width == 0 || height == 0);
        assert_eq!(grid.get(0), None);
        return;
    }

    let i: usize = kani::any();
    kani::assume(i < grid.len());
    let ti = grid.get(i).unwrap();
    assert!(!ti.is_empty());
    assert!(ti.right() <= width && ti.bottom() <= height);

    let j: usize = kani::any();
    kani::assume(j < grid.len() && j != i);
    let tj = grid.get(j).unwrap();
    assert!(!ti.intersects(tj));
}
