use super::{inflated_bbox_intersects, stroke_cull_margin_bits};
use crate::render::path::PathCmd;
use crate::render::raster::LineCap;
use crate::types::{Fixed, Point, Rect};

fn any_cap() -> LineCap {
    match kani::any::<u8>() % 3 {
        0 => LineCap::Butt,
        1 => LineCap::Round,
        _ => LineCap::Square,
    }
}

#[kani::proof]
fn proof_stroke_cull_margin_bounds_all_caps_joins_without_overflow() {
    let width_bits: i32 = kani::any();
    kani::assume((1..=2048 * 256).contains(&width_bits));
    let phys_width = Fixed::from_bits(width_bits);

    let miter_bits: i32 = kani::any();
    kani::assume((0..=32 * 256).contains(&miter_bits));
    let miter_limit = Fixed::from_bits(miter_bits);

    let cap = any_cap();
    let single: bool = kani::any();
    let two_cmds = [PathCmd::MoveTo(Point::ZERO), PathCmd::LineTo(Point::ZERO)];
    let three_cmds = [
        PathCmd::MoveTo(Point::ZERO),
        PathCmd::LineTo(Point::ZERO),
        PathCmd::Close,
    ];
    let cmds: &[PathCmd] = if single { &two_cmds } else { &three_cmds };

    let margin = stroke_cull_margin_bits(cmds, phys_width, cap, miter_limit)
        .expect("bounded stroke width and miter limit must not overflow margin");

    let w = i64::from(width_bits);
    let half = (w + 1) >> 1;
    let pad = i64::from(Fixed::from_int(2).to_bits());
    assert!(margin >= half + pad);
    if single && cap == LineCap::Square {
        assert!(margin >= w + pad);
    }
    if !single {
        let limit = i64::from(miter_limit.max(Fixed::from_int(2)).to_bits());
        let miter = (half * limit + 255) >> 8;
        assert!(margin >= w + pad);
        assert!(margin >= miter + pad);
    }
}

#[kani::proof]
fn proof_stroke_cull_margin_extreme_values_never_panic() {
    let width_bits: i32 = match kani::any::<u8>() % 4 {
        0 => 1,
        1 => 256,
        2 => i32::MAX / 2,
        _ => i32::MAX,
    };
    let miter_bits: i32 = match kani::any::<u8>() % 4 {
        0 => i32::MIN,
        1 => 0,
        2 => 1024,
        _ => i32::MAX,
    };
    let cmds = [
        PathCmd::MoveTo(Point::ZERO),
        PathCmd::LineTo(Point::ZERO),
        PathCmd::Close,
    ];
    let _ = stroke_cull_margin_bits(
        &cmds,
        Fixed::from_bits(width_bits),
        any_cap(),
        Fixed::from_bits(miter_bits),
    );
}

#[kani::proof]
fn proof_inflated_bbox_intersects_is_conservative_and_no_overflow() {
    let raw_x: i32 = kani::any();
    let raw_y: i32 = kani::any();
    let raw_w: i32 = kani::any();
    let raw_h: i32 = kani::any();
    kani::assume(raw_w >= 0 && raw_h >= 0);

    let clip_x: i32 = kani::any();
    let clip_y: i32 = kani::any();
    let clip_w: i32 = kani::any();
    let clip_h: i32 = kani::any();
    kani::assume(clip_w >= 0 && clip_h >= 0);

    let margin_bits: i64 = kani::any();
    kani::assume((0..=(1i64 << 40)).contains(&margin_bits));

    let raw_bbox = Rect {
        x: Fixed::from_bits(raw_x),
        y: Fixed::from_bits(raw_y),
        w: Fixed::from_bits(raw_w),
        h: Fixed::from_bits(raw_h),
    };
    let clip = Rect {
        x: Fixed::from_bits(clip_x),
        y: Fixed::from_bits(clip_y),
        w: Fixed::from_bits(clip_w),
        h: Fixed::from_bits(clip_h),
    };

    let hit = inflated_bbox_intersects(raw_bbox, margin_bits, clip);

    // Witness point (px, py) strictly inside both the inflated bbox and clip.
    let px: i64 = kani::any();
    let py: i64 = kani::any();
    let in_inflated = px >= i64::from(raw_x) - margin_bits
        && px < i64::from(raw_x) + i64::from(raw_w) + margin_bits
        && py >= i64::from(raw_y) - margin_bits
        && py < i64::from(raw_y) + i64::from(raw_h) + margin_bits;
    let in_clip = px >= i64::from(clip_x)
        && px < i64::from(clip_x) + i64::from(clip_w)
        && py >= i64::from(clip_y)
        && py < i64::from(clip_y) + i64::from(clip_h);

    if in_inflated && in_clip {
        assert!(hit, "inflated_bbox_intersects must never falsely cull");
    }
}
