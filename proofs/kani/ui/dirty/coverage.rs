use super::PaintCoverage;
use crate::types::{Fixed, Rect};

fn any_int_rect(min_c: i16, max_c: i16, max_ext: i16) -> Rect {
    let x: i16 = kani::any();
    let y: i16 = kani::any();
    let w: i16 = kani::any();
    let h: i16 = kani::any();
    kani::assume((min_c..=max_c).contains(&x));
    kani::assume((min_c..=max_c).contains(&y));
    kani::assume((0..=max_ext).contains(&w));
    kani::assume((0..=max_ext).contains(&h));
    Rect::new(i32::from(x), i32::from(y), i32::from(w), i32::from(h))
}

fn any_subpixel_rect(min_bits: i32, max_bits: i32, max_ext_bits: i32) -> Rect {
    let x: i32 = kani::any();
    let y: i32 = kani::any();
    let w: i32 = kani::any();
    let h: i32 = kani::any();
    kani::assume((min_bits..=max_bits).contains(&x));
    kani::assume((min_bits..=max_bits).contains(&y));
    kani::assume((0..=max_ext_bits).contains(&w));
    kani::assume((0..=max_ext_bits).contains(&h));
    Rect {
        x: Fixed::from_bits(x),
        y: Fixed::from_bits(y),
        w: Fixed::from_bits(w),
        h: Fixed::from_bits(h),
    }
}

fn contains_point(r: Rect, px: Fixed, py: Fixed) -> bool {
    r.w > Fixed::ZERO
        && r.h > Fixed::ZERO
        && px >= r.x
        && px < r.x + r.w
        && py >= r.y
        && py < r.y + r.h
}

fn coverage_contains(cov: PaintCoverage, px: Fixed, py: Fixed) -> bool {
    contains_point(cov.outer, px, py) && !contains_point(cov.excluded, px, py)
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_paint_coverage_frame_regions_exact_disjoint_partition() {
    let outer = any_int_rect(-128, 128, 128);
    let excluded = any_int_rect(-128, 128, 128);
    let cov = PaintCoverage::frame(outer, excluded);

    let mut rects = [Rect::ZERO; 4];
    let mut len = 0usize;
    for r in cov.regions() {
        assert!(r.w > Fixed::ZERO && r.h > Fixed::ZERO);
        rects[len] = r;
        len += 1;
    }

    // Emitted strips are pairwise disjoint (zero overdraw).
    for i in 0..len {
        for j in (i + 1)..len {
            assert!(rects[i].intersect(&rects[j]).is_none());
        }
    }

    // Point-set exactness: union(regions) == outer \ excluded.
    let px = Fixed::from_bits(kani::any());
    let py = Fixed::from_bits(kani::any());
    kani::assume((-256 * 256..=512 * 256).contains(&px.to_bits()));
    kani::assume((-256 * 256..=512 * 256).contains(&py.to_bits()));

    let mut in_regions = false;
    for i in 0..len {
        if contains_point(rects[i], px, py) {
            in_regions = true;
        }
    }
    let expected = contains_point(outer, px, py) && !contains_point(excluded, px, py);
    assert_eq!(in_regions, expected);
    assert_eq!(coverage_contains(cov, px, py), expected);
}

#[kani::proof]
fn proof_paint_coverage_union_and_clipped_sound() {
    let a = PaintCoverage::frame(any_int_rect(-64, 64, 64), any_int_rect(-64, 64, 64));
    let b = PaintCoverage::frame(any_int_rect(-64, 64, 64), any_int_rect(-64, 64, 64));
    let clip = any_int_rect(-64, 64, 64);

    let px_i: i16 = kani::any();
    let py_i: i16 = kani::any();
    kani::assume((-128..=256).contains(&px_i) && (-128..=256).contains(&py_i));
    let px = Fixed::from_int(i32::from(px_i));
    let py = Fixed::from_int(i32::from(py_i));

    // Union conservatively covers every pixel from either input.
    let u = a.union(b);
    if coverage_contains(a, px, py) || coverage_contains(b, px, py) {
        assert!(coverage_contains(u, px, py));
    }

    // Clipped is exact intersection with clip rectangle.
    let clipped = a.clipped(clip);
    assert_eq!(
        coverage_contains(clipped, px, py),
        coverage_contains(a, px, py) && contains_point(clip, px, py),
    );
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_paint_coverage_pixel_aligned_conservative_and_idempotent() {
    let outer = any_subpixel_rect(-16 * 256, 16 * 256, 16 * 256);
    let excluded = any_subpixel_rect(-16 * 256, 16 * 256, 16 * 256);
    let cov = PaintCoverage::frame(outer, excluded);

    let aligned = cov.pixel_aligned();
    // Idempotence: aligning an already pixel-aligned coverage is a fixed point.
    assert_eq!(aligned.pixel_aligned(), aligned);

    for r in aligned.regions() {
        assert!(r.is_aligned());
        assert!(r.w > Fixed::ZERO && r.h > Fixed::ZERO);
    }

    // Conservative hull: every subpixel point in `cov` remains covered by `aligned`.
    let px_bits: i32 = kani::any();
    let py_bits: i32 = kani::any();
    kani::assume((-32 * 256..=64 * 256).contains(&px_bits));
    kani::assume((-32 * 256..=64 * 256).contains(&py_bits));
    let px = Fixed::from_bits(px_bits);
    let py = Fixed::from_bits(py_bits);

    if coverage_contains(cov, px, py) {
        assert!(coverage_contains(aligned, px, py));
    }
}
