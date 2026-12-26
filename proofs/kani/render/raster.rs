use super::{Fixed, Point, cross_i64, isqrt_u64, isqrt_u128, line_intersect_inner};
use crate::render::path::{PathCmd, inward_border_ring_commands};
use crate::types::Rect;

#[kani::proof]
#[kani::unwind(10)]
fn proof_isqrt_u64_exact_floor_sqrt() {
    // Cover small values (16-bit), 32-bit boundary, and u64::MAX boundary without
    // exploding SAT bit-width across chained Newton divisions.
    let mode: u8 = kani::any();
    kani::assume(mode < 3);
    let n: u64 = match mode {
        0 => {
            let v: u16 = kani::any();
            u64::from(v)
        }
        1 => {
            let off: u8 = kani::any();
            (1u64 << 32) - 16 + u64::from(off)
        }
        _ => {
            let delta: u8 = kani::any();
            u64::MAX - u64::from(delta)
        }
    };

    let r = isqrt_u64(n);
    let r_wide = u128::from(r);
    let n_wide = u128::from(n);
    assert!(r_wide * r_wide <= n_wide);
    let next = r_wide + 1;
    assert!(next * next > n_wide);
}

#[kani::proof]
#[kani::unwind(10)]
fn proof_isqrt_u128_exact_floor_sqrt() {
    // Cover low values, u64 overflow boundary (dx^2 + dy^2 > u64::MAX), and u128::MAX boundary.
    let mode: u8 = kani::any();
    kani::assume(mode < 3);
    let n: u128 = match mode {
        0 => {
            let v: u8 = kani::any();
            u128::from(v)
        }
        1 => {
            let delta: u8 = kani::any();
            (1u128 << 64) - 8 + u128::from(delta)
        }
        _ => {
            let delta: u8 = kani::any();
            u128::MAX - u128::from(delta)
        }
    };

    let r = isqrt_u128(n);
    let r_wide = u128::from(r);
    assert!(r_wide * r_wide <= n);
    if r < u64::MAX {
        let next = r_wide + 1;
        assert!(next * next > n);
    }
}

#[kani::proof]
fn proof_line_intersect_inner_bounded_in_incident_segments() {
    let x1: i8 = kani::any();
    let y1: i8 = kani::any();
    let x2: i8 = kani::any();
    let y2: i8 = kani::any();
    let d1x: i8 = kani::any();
    let d1y: i8 = kani::any();
    let d2x: i8 = kani::any();
    let d2y: i8 = kani::any();

    kani::assume((-32..=32).contains(&x1));
    kani::assume((-32..=32).contains(&y1));
    kani::assume((-32..=32).contains(&x2));
    kani::assume((-32..=32).contains(&y2));
    kani::assume((-32..=32).contains(&d1x));
    kani::assume((-32..=32).contains(&d1y));
    kani::assume((-32..=32).contains(&d2x));
    kani::assume((-32..=32).contains(&d2y));

    let p1 = Point {
        x: Fixed::from_bits(i32::from(x1)),
        y: Fixed::from_bits(i32::from(y1)),
    };
    let p2 = Point {
        x: Fixed::from_bits(i32::from(x2)),
        y: Fixed::from_bits(i32::from(y2)),
    };
    let d1 = (i64::from(d1x), i64::from(d1y));
    let d2 = (i64::from(d2x), i64::from(d2y));
    let denom_64 = cross_i64(d1.0, d1.1, d2.0, d2.1);

    if let Some(pt) = line_intersect_inner(p1, d1, p2, d2, denom_64) {
        // Because `-1 <= t <= 0`, `p1 + t*d1` MUST lie inside the convex hull of incident
        // offset segment 1 (`[p1 - d1, p1]`), proving band-culling margin soundness.
        let s1_start_x = i64::from(x1) - d1.0;
        let s1_end_x = i64::from(x1);
        let lo_x = s1_start_x.min(s1_end_x);
        let hi_x = s1_start_x.max(s1_end_x);

        let s1_start_y = i64::from(y1) - d1.1;
        let s1_end_y = i64::from(y1);
        let lo_y = s1_start_y.min(s1_end_y);
        let hi_y = s1_start_y.max(s1_end_y);

        let px = i64::from(pt.x.to_bits());
        let py = i64::from(pt.y.to_bits());
        assert!(px >= lo_x && px <= hi_x);
        assert!(py >= lo_y && py <= hi_y);
    }
}

#[kani::proof]
#[kani::unwind(11)]
fn proof_inward_border_ring_commands_bounded_and_panic_free() {
    let w: i8 = kani::any();
    let h: i8 = kani::any();
    let bw: i8 = kani::any();
    let r: i8 = kani::any();

    kani::assume((-2..=32).contains(&w));
    kani::assume((-2..=32).contains(&h));
    kani::assume((-1..=16).contains(&bw));
    kani::assume((-1..=16).contains(&r));

    // `rounded_rect_commands` is translation-invariant in (x, y).
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(i32::from(w)),
        Fixed::from_int(i32::from(h)),
    );
    let width = Fixed::from_int(i32::from(bw));
    let radius = Fixed::from_int(i32::from(r));

    let ring = inward_border_ring_commands(area, width, radius);
    if width <= Fixed::ZERO || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO {
        assert!(ring.is_none());
        return;
    }

    let Some(ring) = ring else {
        unreachable!("positive area and border width must emit a border ring");
    };
    let cmds = ring.commands();
    assert!((5..=20).contains(&cmds.len()));

    let min_x = area.x;
    let max_x = area.x + area.w;
    let min_y = area.y;
    let max_y = area.y + area.h;
    let check_pt = |p: Point| {
        assert!(p.x >= min_x && p.x <= max_x);
        assert!(p.y >= min_y && p.y <= max_y);
    };

    // Universal quantification over every emitted command in the ring.
    let idx: usize = kani::any();
    kani::assume(idx < cmds.len());
    match &cmds[idx] {
        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => check_pt(*p),
        PathCmd::QuadTo { ctrl, end } => {
            check_pt(*ctrl);
            check_pt(*end);
        }
        PathCmd::CubicTo { ctrl1, ctrl2, end } => {
            check_pt(*ctrl1);
            check_pt(*ctrl2);
            check_pt(*end);
        }
        PathCmd::Close => {}
    }
}
