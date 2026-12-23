use super::{DirtyRegions, ExactDirtyRegions, RegionShift};
use crate::surface::RedrawStrategy;
use crate::types::{Fixed, PhysicalRect, Rect, Viewport};

fn any_small_rect(min_c: i8, max_c: i8, max_ext: i8) -> Rect {
    let x: i8 = kani::any();
    let y: i8 = kani::any();
    let w: i8 = kani::any();
    let h: i8 = kani::any();
    kani::assume((min_c..=max_c).contains(&x));
    kani::assume((min_c..=max_c).contains(&y));
    kani::assume((0..=max_ext).contains(&w));
    kani::assume((0..=max_ext).contains(&h));
    Rect::new(i32::from(x), i32::from(y), i32::from(w), i32::from(h))
}

fn covers_pixel(rect: Rect, px: i32, py: i32) -> bool {
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return false;
    }
    let (x0, y0, x1, y1) = rect.pixel_bounds();
    x0 <= px && px < x1 && y0 <= py && py < y1
}

fn contains_phys(rect: PhysicalRect, px: u16, py: u16) -> bool {
    !rect.is_empty() && px >= rect.x() && px < rect.right() && py >= rect.y() && py < rect.bottom()
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_exact_dirty_regions_prepare_acknowledge_never_loses_marks() {
    let r0 = if kani::any() {
        Rect::new(0, 0, 2, 2)
    } else {
        Rect::ZERO
    };
    let r1 = any_small_rect(0, 3, 2);

    let do_prepare: bool = kani::any();
    let do_interleaved_mark: bool = kani::any();

    let mut exact = ExactDirtyRegions::default();
    let rev0 = exact.revision();
    exact.mark(r0);
    assert_eq!(exact.revision(), rev0.wrapping_add(1));

    let mut collected = alloc::vec::Vec::with_capacity(super::EXACT_DIRTY_REGION_CAPACITY);
    if do_prepare {
        exact.prepare_into(&mut collected);
    }
    if do_interleaved_mark {
        exact.mark(r1);
        assert_eq!(exact.revision(), rev0.wrapping_add(2));
    }

    exact.acknowledge();

    let px: u8 = kani::any();
    let py: u8 = kani::any();
    kani::assume(px <= 5 && py <= 5);
    let (px, py) = (i32::from(px), i32::from(py));

    let r0_nonempty = r0.w > Fixed::ZERO && r0.h > Fixed::ZERO;
    let r1_nonempty = r1.w > Fixed::ZERO && r1.h > Fixed::ZERO;

    if do_prepare && !do_interleaved_mark {
        // Uninterrupted prepare -> acknowledge must have collected r0 and cleared pending state.
        assert!(exact.is_empty());
        if covers_pixel(r0, px, py) {
            let mut in_collected = false;
            for r in &collected {
                if covers_pixel(*r, px, py) {
                    in_collected = true;
                }
            }
            assert!(in_collected);
        }
    } else {
        // Either acknowledge ran without prepare, or a new mark arrived after prepare:
        // pending regions MUST retain every marked pixel.
        let mut retained = false;
        for r in exact.regions.as_slice() {
            if covers_pixel(*r, px, py) {
                retained = true;
            }
        }
        if r0_nonempty && covers_pixel(r0, px, py) {
            assert!(retained);
        }
        if do_interleaved_mark && r1_nonempty && covers_pixel(r1, px, py) {
            assert!(retained);
        }
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_dirty_regions_physical_redraw_full_and_bounding_box_sound() {
    let pw: u8 = kani::any();
    let ph: u8 = kani::any();
    kani::assume(pw <= 16 && ph <= 16);

    let scale_tag: u8 = kani::any();
    kani::assume(scale_tag < 3);
    let scale = match scale_tag {
        0 => Fixed::ONE,
        1 => Fixed::from_bits(384), // 1.5
        _ => Fixed::from_int(2),    // 2.0
    };
    let vp = Viewport::new(u16::from(pw), u16::from(ph), scale);

    let full: bool = kani::any();
    let r0 = any_small_rect(-2, 10, 6);
    let r1 = any_small_rect(-2, 10, 6);

    let mut dirty = DirtyRegions::with_rect_capacity(2);
    dirty.mark(r0);
    dirty.mark(r1);

    let damage = dirty.physical_redraw(vp, full, RedrawStrategy::BoundingBox);
    let out = damage.as_slice();
    assert!(out.len() <= 1);
    if let Some(&rect) = out.first() {
        assert!(!rect.is_empty());
        assert!(rect.right() <= u16::from(pw));
        assert!(rect.bottom() <= u16::from(ph));
    }

    if full {
        if pw == 0 || ph == 0 {
            assert!(out.is_empty());
        } else {
            assert_eq!(
                out,
                &[PhysicalRect::from_size(u16::from(pw), u16::from(ph))]
            );
        }
        return;
    }

    let p0 = vp.physical_rect(r0);
    let p1 = vp.physical_rect(r1);
    if pw > 0 && ph > 0 {
        let px: u8 = kani::any();
        let py: u8 = kani::any();
        kani::assume(px < pw && py < ph);
        let (px, py) = (u16::from(px), u16::from(py));
        if p0.is_some_and(|r| contains_phys(r, px, py))
            || p1.is_some_and(|r| contains_phys(r, px, py))
        {
            assert!(out.len() == 1 && contains_phys(out[0], px, py));
        }
    }
}

#[kani::proof]
fn proof_dirty_regions_physical_redraw_adaptive_empty_and_single_rect_sound() {
    let pw: u8 = kani::any();
    let ph: u8 = kani::any();
    kani::assume(pw <= 16 && ph <= 16);
    let scale_tag: u8 = kani::any();
    kani::assume(scale_tag < 3);
    let scale = match scale_tag {
        0 => Fixed::ONE,
        1 => Fixed::from_bits(384), // 1.5
        _ => Fixed::from_int(2),    // 2.0
    };
    let vp = Viewport::new(u16::from(pw), u16::from(ph), scale);

    let mut empty = DirtyRegions::new();
    assert!(
        empty
            .physical_redraw(vp, false, RedrawStrategy::Adaptive)
            .as_slice()
            .is_empty()
    );

    let r0 = any_small_rect(-2, 10, 6);
    let mut dirty = DirtyRegions::with_rect_capacity(1);
    dirty.mark(r0);

    let damage = dirty.physical_redraw(vp, false, RedrawStrategy::Adaptive);
    let out = damage.as_slice();
    match vp.physical_rect(r0) {
        Some(expected) => {
            assert_eq!(out, &[expected]);
            assert!(!expected.is_empty());
            assert!(expected.right() <= u16::from(pw));
            assert!(expected.bottom() <= u16::from(ph));
        }
        None => {
            assert!(out.is_empty());
        }
    }
}

#[kani::proof]
fn proof_dirty_regions_physical_rect_rect_bridge_roundtrip_and_no_panic() {
    // Proves the full-u16 compositional bridge inside `DirtyRegions::physical_redraw`:
    // 1. Any non-empty PhysicalRect converts losslessly to an aligned positive Q24.8 Rect.
    // 2. Any non-empty aligned normalized Rect inside [0, pw) x [0, ph) converts back
    //    via `PhysicalRect::new` without panicking, preserving exact pixel coverage.
    let pw: u16 = kani::any();
    let ph: u16 = kani::any();
    let x: u16 = kani::any();
    let y: u16 = kani::any();
    let w: u16 = kani::any();
    let h: u16 = kani::any();
    kani::assume(w >= 1 && h >= 1);
    kani::assume(u32::from(x) + u32::from(w) <= u32::from(pw));
    kani::assume(u32::from(y) + u32::from(h) <= u32::from(ph));

    let area = PhysicalRect::new(x, y, w, h).unwrap();
    let logical = Rect::new(area.x(), area.y(), area.width(), area.height());
    assert!(logical.is_aligned());
    assert!(logical.w > Fixed::ZERO && logical.h > Fixed::ZERO);
    assert_eq!(
        logical.pixel_bounds(),
        (
            i32::from(area.x()),
            i32::from(area.y()),
            i32::from(area.right()),
            i32::from(area.bottom()),
        )
    );

    let Some(back) = PhysicalRect::new(
        logical.x.to_int() as u16,
        logical.y.to_int() as u16,
        logical.w.to_int() as u16,
        logical.h.to_int() as u16,
    ) else {
        unreachable!("target-clipped normalized rect must convert back to PhysicalRect");
    };
    assert_eq!(back, area);
    assert!(!back.is_empty());
    assert!(back.right() <= pw);
    assert!(back.bottom() <= ph);

    let px: u16 = kani::any();
    let py: u16 = kani::any();
    assert_eq!(
        covers_pixel(logical, i32::from(px), i32::from(py)),
        contains_phys(back, px, py),
    );
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_dirty_regions_flatten_shifts_and_bounding_rect_sound() {
    let r0 = any_small_rect(-16, 16, 16);
    let s0 = any_small_rect(-16, 16, 16);

    let mut dirty = DirtyRegions::with_rect_capacity(2);
    dirty.mark(r0);
    dirty.shifts = alloc::vec::Vec::with_capacity(1);
    dirty.shifts.push(RegionShift {
        area: s0,
        dx: Fixed::from_int(2),
        dy: Fixed::from_int(-1),
    });

    let bbox_before = dirty.bounding_rect();
    let flattened = dirty.flatten_shifts();
    assert!(flattened.shifts.is_empty());
    let bbox_after = flattened.bounding_rect();
    assert_eq!(bbox_before, bbox_after);

    let px: i8 = kani::any();
    let py: i8 = kani::any();
    kani::assume((-16..=32).contains(&px) && (-16..=32).contains(&py));
    let (px, py) = (i32::from(px), i32::from(py));

    let in_input = covers_pixel(r0, px, py) || covers_pixel(s0, px, py);
    let mut in_flat = false;
    for r in flattened.affected_regions() {
        if covers_pixel(r, px, py) {
            in_flat = true;
        }
    }
    assert_eq!(in_flat, in_input);
    if in_input {
        let Some(bbox) = bbox_after else {
            unreachable!("non-empty dirty plan must have Some bounding_rect");
        };
        assert!(covers_pixel(bbox, px, py));
    }
}
