use super::{RegionSet, forms_rectangle, merge_cost, merged_interval, normalize_into, scan_bands};
use crate::types::{Fixed, Rect};

fn any_aligned_rect(min_coord: i16, max_coord: i16, max_extent: i16) -> Rect {
    let x: i16 = kani::any();
    let y: i16 = kani::any();
    let w: i16 = kani::any();
    let h: i16 = kani::any();
    kani::assume((min_coord..=max_coord).contains(&x));
    kani::assume((min_coord..=max_coord).contains(&y));
    kani::assume((1..=max_extent).contains(&w));
    kani::assume((1..=max_extent).contains(&h));
    Rect::new(i32::from(x), i32::from(y), i32::from(w), i32::from(h))
}

fn any_screen_rect(max_coord: u8, max_extent: u8) -> Rect {
    // Non-negative screen pixel coordinates keep upper bits of `u64` area
    // products zero so CBMC collapses 64-bit multipliers to small circuits.
    let x: u8 = kani::any();
    let y: u8 = kani::any();
    let w: u8 = kani::any();
    let h: u8 = kani::any();
    kani::assume(x <= max_coord && y <= max_coord);
    kani::assume(w >= 1 && w <= max_extent && h >= 1 && h <= max_extent);
    Rect::new(i32::from(x), i32::from(y), i32::from(w), i32::from(h))
}

fn covers_pixel(rect: Rect, px: i32, py: i32) -> bool {
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return false;
    }
    let (x0, y0, x1, y1) = rect.pixel_bounds();
    x0 <= px && px < x1 && y0 <= py && py < y1
}

#[kani::proof]
fn proof_pixel_bounds_tightly_covers_subpixel_rect() {
    let x_bits: i32 = kani::any();
    let y_bits: i32 = kani::any();
    let w_bits: i32 = kani::any();
    let h_bits: i32 = kani::any();
    kani::assume((-4096 * 256..=4096 * 256).contains(&x_bits));
    kani::assume((-4096 * 256..=4096 * 256).contains(&y_bits));
    kani::assume((1..=4096 * 256).contains(&w_bits));
    kani::assume((1..=4096 * 256).contains(&h_bits));

    let rect = Rect {
        x: Fixed::from_bits(x_bits),
        y: Fixed::from_bits(y_bits),
        w: Fixed::from_bits(w_bits),
        h: Fixed::from_bits(h_bits),
    };

    let (x0, y0, x1, y1) = rect.pixel_bounds();
    let aligned = Rect::new(x0, y0, x1 - x0, y1 - y0);

    assert!(aligned.is_aligned());
    assert!(aligned.w > Fixed::ZERO && aligned.h > Fixed::ZERO);
    // Conservative hull: covers the entire subpixel rectangle.
    assert!(aligned.x <= rect.x && aligned.y <= rect.y);
    assert!(aligned.x + aligned.w >= rect.x + rect.w);
    assert!(aligned.y + aligned.h >= rect.y + rect.h);
    // Tight hull: shrinking any edge by 1 pixel would expose part of `rect`.
    assert!(aligned.x + Fixed::ONE > rect.x);
    assert!(aligned.y + Fixed::ONE > rect.y);
    assert!(aligned.x + aligned.w - Fixed::ONE < rect.x + rect.w);
    assert!(aligned.y + aligned.h - Fixed::ONE < rect.y + rect.h);
}

#[kani::proof]
fn proof_forms_rectangle_union_is_exact_point_set() {
    let a = any_aligned_rect(-4096, 4096, 4096);
    let b = any_aligned_rect(-4096, 4096, 4096);
    if !forms_rectangle(a, b) {
        return;
    }

    let u = a.union(&b);
    assert!(u.is_aligned());
    assert!(u.w > Fixed::ZERO && u.h > Fixed::ZERO);

    let px: i32 = kani::any();
    let py: i32 = kani::any();
    assert_eq!(
        covers_pixel(u, px, py),
        covers_pixel(a, px, py) || covers_pixel(b, px, py),
    );
}

#[kani::proof]
fn proof_merge_cost_sound_and_zero_for_exact_unions() {
    let a = any_screen_rect(15, 15);
    let b = any_screen_rect(15, 15);

    // Proves `merge_cost` never underflows or overflows in u64 and is exact 0
    // whenever `forms_rectangle(a, b)` holds.
    let cost = merge_cost(a, b);
    if forms_rectangle(a, b) {
        assert_eq!(cost, 0);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_region_set_insert_and_merge_preserves_coverage() {
    let r0 = any_screen_rect(3, 3);
    let r1 = any_screen_rect(3, 3);

    let mut set = RegionSet::<2>::new();
    set.insert(r0);
    set.insert(r1);

    let out = set.as_slice();
    assert!((1..=2).contains(&out.len()));
    assert!(out[0].is_aligned() && out[0].w > Fixed::ZERO && out[0].h > Fixed::ZERO);
    if out.len() == 2 {
        assert!(out[1].is_aligned() && out[1].w > Fixed::ZERO && out[1].h > Fixed::ZERO);
    }

    let px: u8 = kani::any();
    let py: u8 = kani::any();
    kani::assume(px <= 6 && py <= 6);
    let (px, py) = (i32::from(px), i32::from(py));
    let in_input = covers_pixel(r0, px, py) || covers_pixel(r1, px, py);
    let in_output =
        covers_pixel(out[0], px, py) || (out.len() == 2 && covers_pixel(out[1], px, py));
    assert_eq!(in_output, in_input);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_region_set_eviction_preserves_coverage() {
    // Anchor two disjoint slots in capacity 2, then insert an arbitrary third
    // rectangle covering all geometric relations (disjoint, bridging, overlapping,
    // touching, containing) to verify cheapest_pair eviction never drops pixels.
    let r0 = Rect::new(0, 0, 2, 2);
    let r1 = Rect::new(4, 0, 2, 2);
    let r2 = any_screen_rect(6, 4);

    let mut set = RegionSet::<2>::new();
    set.insert(r0);
    set.insert(r1);
    set.insert(r2);

    let out = set.as_slice();
    assert!((1..=2).contains(&out.len()));
    assert!(out[0].is_aligned() && out[0].w > Fixed::ZERO && out[0].h > Fixed::ZERO);
    if out.len() == 2 {
        assert!(out[1].is_aligned() && out[1].w > Fixed::ZERO && out[1].h > Fixed::ZERO);
    }

    let px: u8 = kani::any();
    let py: u8 = kani::any();
    kani::assume(px <= 10 && py <= 10);
    let (px, py) = (i32::from(px), i32::from(py));
    if covers_pixel(r0, px, py) || covers_pixel(r1, px, py) || covers_pixel(r2, px, py) {
        let covered =
            covers_pixel(out[0], px, py) || (out.len() == 2 && covers_pixel(out[1], px, py));
        assert!(covered);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_merged_interval_exact_and_disjoint_for_two_rects() {
    let a = any_aligned_rect(-256, 256, 256);
    let b = any_aligned_rect(-256, 256, 256);

    let key = |r: Rect| (r.x, r.y, r.w, r.h);
    let sorted = if key(a) <= key(b) { [a, b] } else { [b, a] };

    let top_px: i16 = kani::any();
    let h_px: i16 = kani::any();
    kani::assume((-256..=512).contains(&top_px));
    kani::assume((1..=256).contains(&h_px));
    let top = Fixed::from_int(i32::from(top_px));
    let bottom = Fixed::from_int(i32::from(top_px) + i32::from(h_px));

    let first = merged_interval(&sorted, top, bottom, None);
    let second = first.and_then(|(_, right)| merged_interval(&sorted, top, bottom, Some(right)));
    if let Some((_, right2)) = second {
        // Two rectangles can produce at most two disjoint intervals in a band.
        assert!(merged_interval(&sorted, top, bottom, Some(right2)).is_none());
    }
    if let (Some((l0, r0)), Some((l1, r1))) = (first, second) {
        assert!(l0 < r0 && r0 < l1 && l1 < r1);
    }

    let x_px: i16 = kani::any();
    kani::assume((-256..=512).contains(&x_px));
    let x = Fixed::from_int(i32::from(x_px));

    let active = |rect: Rect| {
        rect.y <= top && rect.y + rect.h >= bottom && rect.x <= x && x < rect.x + rect.w
    };
    let in_input = active(a) || active(b);
    let in_output =
        first.is_some_and(|(l, r)| l <= x && x < r) || second.is_some_and(|(l, r)| l <= x && x < r);
    assert_eq!(in_output, in_input);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_scan_bands_exact_disjoint_for_two_rects() {
    let a = any_screen_rect(4, 3);
    let b = any_screen_rect(4, 3);

    let key = |r: Rect| (r.x, r.y, r.w, r.h);
    let sorted = if key(a) <= key(b) { [a, b] } else { [b, a] };

    // Two arbitrary overlapping rectangles decompose into at most 3 disjoint bands.
    let mut output = [Rect::ZERO; 3];
    let Some(len) = scan_bands(&sorted, &mut output) else {
        unreachable!("two rectangles always fit in 3 bands");
    };
    assert!((1..=3).contains(&len));

    for i in 0..len {
        assert!(output[i].is_aligned() && output[i].w > Fixed::ZERO && output[i].h > Fixed::ZERO);
        for j in (i + 1)..len {
            assert!(output[i].intersect(&output[j]).is_none());
        }
    }

    let px: u8 = kani::any();
    let py: u8 = kani::any();
    kani::assume(px <= 7 && py <= 7);
    let (px, py) = (i32::from(px), i32::from(py));
    let in_input = covers_pixel(a, px, py) || covers_pixel(b, px, py);
    let mut in_output = false;
    for i in 0..len {
        if covers_pixel(output[i], px, py) {
            in_output = true;
        }
    }
    assert_eq!(in_output, in_input);
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_normalize_into_bounded_capacity_terminates_and_preserves_coverage() {
    // Anchor r0 at [0, 2) x [0, 2) and test symbolic r1 across empty, contained,
    // exact horizontal/vertical merge (direct scan_bands success) and disjoint/L-shape
    // (exceeds cap 1 -> fallback cheapest_pair merge -> bounded termination).
    let r0 = Rect::new(0, 0, 2, 2);
    let x1: u8 = kani::any();
    let w1: u8 = kani::any();
    let h1: u8 = kani::any();
    let y1: i32 = if kani::any() { 0 } else { 2 };
    kani::assume(x1 <= 3 && w1 <= 2 && h1 <= 2);
    let r1 = Rect::new(i32::from(x1), y1, i32::from(w1), i32::from(h1));

    let mut input = alloc::vec::Vec::with_capacity(2);
    input.push(r0);
    input.push(r1);

    let mut output = [Rect::ZERO; 1];
    let len = normalize_into(&mut input, &mut output);

    assert!(input.is_empty());
    assert_eq!(len, 1);
    assert!(output[0].is_aligned() && output[0].w > Fixed::ZERO && output[0].h > Fixed::ZERO);

    let px: u8 = kani::any();
    let py: u8 = kani::any();
    kani::assume(px <= 5 && py <= 4);
    let (px, py) = (i32::from(px), i32::from(py));
    if covers_pixel(r0, px, py) || covers_pixel(r1, px, py) {
        assert!(covers_pixel(output[0], px, py));
    }
}
