use super::{MonotonicSpanCursor, outside_radius_sq, radial_cov, within_radius_sq};

#[kani::proof]
#[kani::unwind(5)]
fn proof_monotonic_span_cursor_step_within_matches_bruteforce() {
    let r_px: i32 = if kani::any() { 4 } else { 8 };
    let r_raw = r_px << 8;
    let r_sq = (r_raw as u64) * (r_raw as u64);

    let cx_px: i32 = if kani::any() { 0 } else { 3 };
    let cx_sub: i32 = if kani::any() { 0 } else { 128 };
    let cx_raw = i64::from((cx_px << 8) + cx_sub);

    let cy_raw = i64::from(4i32 << 8);
    let py0: i32 = kani::any();
    kani::assume((2..=5).contains(&py0));
    let py1 = py0 + 1;

    let dy0 = (((py0 as i64) << 8) + 128) - cy_raw;
    let dy1 = (((py1 as i64) << 8) + 128) - cy_raw;
    let dy0_sq = (dy0 * dy0) as u64;
    let dy1_sq = (dy1 * dy1) as u64;
    kani::assume(dy0_sq <= (r_sq >> 1) && dy1_sq <= (r_sq >> 1));

    let rem0 = (r_sq - dy0_sq) as u32;
    let dx0_u16: u16 = kani::any();
    kani::assume(dx0_u16 <= r_raw as u16);
    let dx0 = u32::from(dx0_u16);
    kani::assume(dx0 * dx0 <= rem0 && (dx0 + 1) * (dx0 + 1) > rem0);

    let mut cur = MonotonicSpanCursor::default();
    let (a0, b0) = cur.step_within(py0, dy0_sq, cx_raw, r_sq, || i64::from(dx0));
    let (a1, b1) = cur.step_within(py1, dy1_sq, cx_raw, r_sq, || {
        unreachable!("mid-band py1 must use O(1) cursor without fallback")
    });
    assert!(a0 <= b0 && a1 <= b1);

    let qx: i32 = kani::any();
    kani::assume((cx_px - r_px - 2..=cx_px + r_px + 2).contains(&qx));
    assert_eq!(
        within_radius_sq(qx, cx_raw, dy0_sq, r_sq),
        qx >= a0 && qx < b0
    );
    assert_eq!(
        within_radius_sq(qx, cx_raw, dy1_sq, r_sq),
        qx >= a1 && qx < b1
    );
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_monotonic_span_cursor_step_strict_inside_matches_bruteforce() {
    let r_px: i32 = if kani::any() { 4 } else { 8 };
    let r_raw = r_px << 8;
    let r_sq = (r_raw as u64) * (r_raw as u64);

    let cx_px: i32 = if kani::any() { 0 } else { 3 };
    let cx_sub: i32 = if kani::any() { 0 } else { 128 };
    let cx_raw = i64::from((cx_px << 8) + cx_sub);

    let cy_raw = i64::from(4i32 << 8);
    let py0: i32 = kani::any();
    kani::assume((2..=5).contains(&py0));
    let py1 = py0 + 1;

    let dy0 = (((py0 as i64) << 8) + 128) - cy_raw;
    let dy1 = (((py1 as i64) << 8) + 128) - cy_raw;
    let dy0_sq = (dy0 * dy0) as u64;
    let dy1_sq = (dy1 * dy1) as u64;
    kani::assume(dy0_sq <= (r_sq >> 1) && dy1_sq <= (r_sq >> 1));

    let rem0 = (r_sq - dy0_sq) as u32;
    let dx0_u16: u16 = kani::any();
    kani::assume(dx0_u16 <= r_raw as u16);
    let dx0 = u32::from(dx0_u16);
    kani::assume(dx0 * dx0 <= rem0 && (dx0 + 1) * (dx0 + 1) > rem0);

    let mut cur = MonotonicSpanCursor::default();
    let (ia0, ib0) = cur.step_strict_inside(py0, dy0_sq, cx_raw, r_sq, || i64::from(dx0));
    let (ia1, ib1) = cur.step_strict_inside(py1, dy1_sq, cx_raw, r_sq, || {
        unreachable!("mid-band py1 must use O(1) cursor without fallback")
    });
    assert!(ia0 <= ib0 && ia1 <= ib1);

    let qx: i32 = kani::any();
    kani::assume((cx_px - r_px - 2..=cx_px + r_px + 2).contains(&qx));
    assert_eq!(
        !outside_radius_sq(qx, cx_raw, dy0_sq, r_sq),
        qx >= ia0 && qx < ib0
    );
    assert_eq!(
        !outside_radius_sq(qx, cx_raw, dy1_sq, r_sq),
        qx >= ia1 && qx < ib1
    );
}

#[kani::proof]
fn proof_radial_cov_bounded_exact_endpoints_and_no_truncation() {
    // Cover small (isqrt path), medium (inv_2r path), and huge (>32768px) radii.
    let r_raw: i32 = match kani::any::<u8>() % 5 {
        0 => 256,
        1 => 4095,
        2 => 4096,
        3 => 65_536,
        _ => 10_000_000,
    };
    let r_aa = (r_raw + 128) as u64;
    let r_solid = (r_raw - 128).max(0) as u64;
    let r_aa_sq = r_aa * r_aa;
    let r_solid_sq = r_solid * r_solid;
    let inv_2r = if r_raw >= 4096 {
        ((1u64 << 32) / (2 * r_raw as u64)) as u32
    } else {
        0
    };

    assert_eq!(radial_cov(0, r_raw, r_solid_sq, r_aa_sq, inv_2r), 256);
    assert_eq!(
        radial_cov(r_solid_sq, r_raw, r_solid_sq, r_aa_sq, inv_2r),
        256
    );
    assert_eq!(radial_cov(r_aa_sq, r_raw, r_solid_sq, r_aa_sq, inv_2r), 0);

    let d2_a: u64 = kani::any();
    let d2_b: u64 = kani::any();
    kani::assume(d2_a <= d2_b && d2_b <= r_aa_sq.saturating_add(1024));
    let cov_a = radial_cov(d2_a, r_raw, r_solid_sq, r_aa_sq, inv_2r);
    let cov_b = radial_cov(d2_b, r_raw, r_solid_sq, r_aa_sq, inv_2r);
    assert!((0..=256).contains(&cov_a));
    assert!((0..=256).contains(&cov_b));
    assert!(
        cov_a >= cov_b,
        "radial coverage must be monotonically non-increasing"
    );
}
