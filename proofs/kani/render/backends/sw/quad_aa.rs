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

#[kani::proof]
#[kani::unwind(7)]
fn proof_edge_row_advance_matches_repeated_steps() {
    use super::PreparedEdge;

    // Directly quantify arbitrary `EdgeRowState` and edge `step_x_q16` (including
    // saturation boundaries) — strictly stronger and avoids 128-bit dot-product blowup.
    let mk_edge = || {
        let step_x_q16: i64 = match kani::any::<u8>() % 5 {
            0 => 0,
            1 => 256,
            2 => -256,
            3 => i64::from(i32::MAX) << 8,
            _ => i64::from(i32::MIN) << 8,
        };
        PreparedEdge {
            base: Point::ZERO,
            nx_bits: step_x_q16 >> 8,
            ny_bits: 0,
            step_x_q16,
        }
    };
    let edges = [mk_edge(), mk_edge(), mk_edge(), mk_edge()];
    let raw: [i64; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let mut row_adv = EdgeRowState { raw };
    let mut row_step = EdgeRowState { raw };

    let n: i32 = i32::from(kani::any::<u8>() % 6);
    row_adv.advance(&edges, n);
    for _ in 0..n {
        row_step.step(&edges);
    }
    for i in 0..4 {
        assert_eq!(row_adv.raw[i], row_step.raw[i]);
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn proof_interior_span_guarantees_full_coverage() {
    let (w, h, shear): (i32, i32, i32) = match kani::any::<u8>() % 3 {
        0 => (6, 4, 0),
        1 => (6, 4, 1),
        _ => (5, 5, -1),
    };
    let f = Fixed::from_int;
    let q = [
        Point::new(f(0), f(0)),
        Point::new(f(w), f(shear)),
        Point::new(f(w - shear), f(h)),
        Point::new(f(0), f(h)),
    ];
    let area = shoelace_signed_area2(&q);
    let edges = prepare_quad_edges(&q, area > 0);

    let y_px: i32 = i32::from(kani::any::<i8>());
    kani::assume((-1..=6).contains(&y_px));
    let x_l: i32 = i32::from(kani::any::<i8>());
    let span_len: i32 = i32::from(kani::any::<u8>() % 7);
    kani::assume((-2..=4).contains(&x_l));
    let x_r = x_l + span_len;

    let cy = f(y_px) + Fixed::HALF;
    let start_row = EdgeRowState::new(&edges, f(x_l) + Fixed::HALF, cy);
    let (int_x0, int_x1) = start_row.interior_span(&edges, x_l, x_r);
    assert!(x_l <= int_x0 && int_x0 <= int_x1 && int_x1 <= x_r);

    if int_x0 < int_x1 {
        let px: i32 = kani::any();
        kani::assume(px >= int_x0 && px < int_x1);
        let mut row = EdgeRowState::new(&edges, f(x_l) + Fixed::HALF, cy);
        row.advance(&edges, px - x_l);
        let cov = quad_pixel_coverage_row_binary(&edges, None, f(px) + Fixed::HALF, cy, &row);
        assert_eq!(cov, Fixed::ONE);
    }
}
