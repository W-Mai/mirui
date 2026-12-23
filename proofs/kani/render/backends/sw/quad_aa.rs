use super::{
    EdgeRowState, prepare_quad_edges, quad_pixel_coverage_row_binary, shoelace_signed_area2,
};
use crate::types::{Fixed, Point};

#[kani::proof]
fn proof_quad_edges_extreme_coords_no_overflow_and_winding_antisymmetry() {
    // Representative extreme Q24.8 quads reaching i32::MIN / i32::MAX boundaries.
    let q = match kani::any::<u8>() % 4 {
        0 => [
            Point::new(Fixed::from_bits(i32::MIN), Fixed::from_bits(i32::MIN)),
            Point::new(Fixed::from_bits(i32::MAX), Fixed::from_bits(i32::MIN)),
            Point::new(Fixed::from_bits(i32::MAX), Fixed::from_bits(i32::MAX)),
            Point::new(Fixed::from_bits(i32::MIN), Fixed::from_bits(i32::MAX)),
        ],
        1 => [
            Point::new(Fixed::from_bits(-10_000_000), Fixed::from_bits(-10_000_000)),
            Point::new(Fixed::from_bits(10_000_000), Fixed::from_bits(-5_000_000)),
            Point::new(Fixed::from_bits(8_000_000), Fixed::from_bits(10_000_000)),
            Point::new(Fixed::from_bits(-9_000_000), Fixed::from_bits(7_000_000)),
        ],
        2 => [
            Point::new(Fixed::from_bits(i32::MIN), Fixed::ZERO),
            Point::new(Fixed::ZERO, Fixed::from_bits(i32::MIN)),
            Point::new(Fixed::from_bits(i32::MAX), Fixed::ZERO),
            Point::new(Fixed::ZERO, Fixed::from_bits(i32::MAX)),
        ],
        _ => [
            Point::new(Fixed::ZERO, Fixed::ZERO),
            Point::new(Fixed::ZERO, Fixed::ZERO),
            Point::new(Fixed::ZERO, Fixed::ZERO),
            Point::new(Fixed::ZERO, Fixed::ZERO),
        ],
    };
    let rev = [q[0], q[3], q[2], q[1]];

    let area_fwd = shoelace_signed_area2(&q);
    let area_rev = shoelace_signed_area2(&rev);
    assert_eq!(area_fwd, -area_rev);

    let cw = area_fwd > 0;
    let edges = prepare_quad_edges(&q, cw);
    let cx = Fixed::from_bits(match kani::any::<u8>() % 5 {
        0 => i32::MIN,
        1 => -10_000_000,
        2 => 0,
        3 => 10_000_000,
        _ => i32::MAX,
    });
    let cy = Fixed::from_bits(match kani::any::<u8>() % 5 {
        0 => i32::MIN,
        1 => -10_000_000,
        2 => 0,
        3 => 10_000_000,
        _ => i32::MAX,
    });
    let mut row = EdgeRowState::new(&edges, cx, cy);
    let cov0 = quad_pixel_coverage_row_binary(&edges, None, cx, cy, &row);
    assert!(cov0 == Fixed::ZERO || cov0 == Fixed::ONE);

    row.step(&edges);
    let cov1 = quad_pixel_coverage_row_binary(&edges, None, cx, cy, &row);
    assert!(cov1 == Fixed::ZERO || cov1 == Fixed::ONE);
}

#[kani::proof]
fn proof_quad_binary_coverage_invariant_under_winding_reversal() {
    // Representative axis-aligned & sheared convex quads; keeps CBMC's i128 edge
    // dots compact while verifying arbitrary pixel center (cx, cy) invariance.
    let (w, h, shear): (i32, i32, i32) = match kani::any::<u8>() % 4 {
        0 => (4, 4, 0),
        1 => (5, 3, 1),
        2 => (4, 5, -1),
        _ => (6, 4, 2),
    };
    let f = Fixed::from_int;
    let q = [
        Point::new(f(0), f(0)),
        Point::new(f(w), f(shear)),
        Point::new(f(w - shear), f(h)),
        Point::new(f(0), f(h)),
    ];
    let area = shoelace_signed_area2(&q);
    assert!(area != 0);

    let rev = [q[0], q[3], q[2], q[1]];
    let area_rev = shoelace_signed_area2(&rev);
    assert_eq!(area_rev, -area);

    let edges_fwd = prepare_quad_edges(&q, area > 0);
    let edges_rev = prepare_quad_edges(&rev, area_rev > 0);

    let cx_i: i8 = kani::any();
    let cy_i: i8 = kani::any();
    kani::assume((-2..=8).contains(&cx_i) && (-2..=8).contains(&cy_i));
    let cx = Fixed::from_int(i32::from(cx_i)) + Fixed::HALF;
    let cy = Fixed::from_int(i32::from(cy_i)) + Fixed::HALF;
    let row_fwd = EdgeRowState::new(&edges_fwd, cx, cy);
    let row_rev = EdgeRowState::new(&edges_rev, cx, cy);

    let cov_fwd = quad_pixel_coverage_row_binary(&edges_fwd, None, cx, cy, &row_fwd);
    let cov_rev = quad_pixel_coverage_row_binary(&edges_rev, None, cx, cy, &row_rev);
    assert_eq!(cov_fwd, cov_rev);
}
