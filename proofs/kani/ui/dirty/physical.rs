use super::{PhysicalDamage, area};
use crate::types::PhysicalRect;
use crate::ui::render_system::DIRTY_PLAN_RECT_CAPACITY;

fn any_phys_rect(max_coord: u8, max_extent: u8) -> PhysicalRect {
    let x: u8 = kani::any();
    let y: u8 = kani::any();
    let w: u8 = kani::any();
    let h: u8 = kani::any();
    kani::assume(x <= max_coord && y <= max_coord);
    kani::assume(w >= 1 && w <= max_extent && h >= 1 && h <= max_extent);
    PhysicalRect::new(u16::from(x), u16::from(y), u16::from(w), u16::from(h)).unwrap()
}

fn contains_pixel(rect: PhysicalRect, px: u16, py: u16) -> bool {
    !rect.is_empty() && px >= rect.x() && px < rect.right() && py >= rect.y() && py < rect.bottom()
}

fn sort_key(r: PhysicalRect) -> (u16, u16, u16, u16) {
    (r.y(), r.x(), r.height(), r.width())
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_physical_damage_coalesce_two_rects_preserves_coverage_disjointness_and_budget() {
    let r0 = any_phys_rect(12, 8);
    let r1 = any_phys_rect(12, 8);
    kani::assume(r0.intersection(r1).is_none());

    let orig_area = u64::from(area(r0)) + u64::from(area(r1));

    let mut damage = PhysicalDamage {
        rects: [PhysicalRect::EMPTY; DIRTY_PLAN_RECT_CAPACITY],
        len: 2,
    };
    damage.rects[0] = r0;
    damage.rects[1] = r1;

    damage.coalesce_redraw();

    let out = damage.as_slice();
    assert!((1..=2).contains(&out.len()));
    assert!(!out[0].is_empty());
    let mut final_area = u64::from(area(out[0]));
    if out.len() == 2 {
        assert!(!out[1].is_empty());
        assert!(sort_key(out[0]) <= sort_key(out[1]));
        assert!(out[0].intersection(out[1]).is_none());
        final_area += u64::from(area(out[1]));
    }

    // Optimality guarantee: total redraw area never exceeds 1.5x original dirty area.
    assert!(final_area * 2 <= orig_area * 3);

    // Soundness guarantee: every original dirty pixel remains covered.
    let px: u8 = kani::any();
    let py: u8 = kani::any();
    kani::assume(px <= 20 && py <= 20);
    let (px, py) = (u16::from(px), u16::from(py));
    if contains_pixel(r0, px, py) || contains_pixel(r1, px, py) {
        let covered =
            contains_pixel(out[0], px, py) || (out.len() == 2 && contains_pixel(out[1], px, py));
        assert!(covered);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_physical_damage_merge_candidate_three_rects_disjoint_and_budget() {
    // Verify `merge_candidate` across all 3-rect disjoint layouts:
    // - partial overlap with any third rect MUST be rejected (`None`)
    // - any accepted candidate absorbs all contained rects, stays strictly disjoint
    //   from every excluded rect, satisfies `2 * area(bounds) <= 3 * original_area`,
    //   and computes exact `extra_area == area(bounds) - sum(member areas)`.
    let r0 = PhysicalRect::new(0, 0, 2, 2).unwrap();
    let r1 = any_phys_rect(6, 3);
    let r2 = any_phys_rect(6, 3);
    kani::assume(r0.intersection(r1).is_none());
    kani::assume(r0.intersection(r2).is_none());
    kani::assume(r1.intersection(r2).is_none());

    let mut damage = PhysicalDamage {
        rects: [PhysicalRect::EMPTY; DIRTY_PLAN_RECT_CAPACITY],
        len: 3,
    };
    damage.rects[0] = r0;
    damage.rects[1] = r1;
    damage.rects[2] = r2;
    crate::core::sort::insertion_sort_by(&mut damage.rects[..3], |a, b| {
        sort_key(*a).cmp(&sort_key(*b))
    });

    let mut original = [0u32; DIRTY_PLAN_RECT_CAPACITY];
    original[0] = area(damage.rects[0]);
    original[1] = area(damage.rects[1]);
    original[2] = area(damage.rects[2]);

    let bounds = match kani::any::<u8>() {
        0 => damage.rects[0].union(damage.rects[1]),
        1 => damage.rects[0].union(damage.rects[2]),
        2 => damage.rects[1].union(damage.rects[2]),
        _ => damage.rects[0]
            .union(damage.rects[1])
            .union(damage.rects[2]),
    };

    let Some(cand) = damage.merge_candidate(bounds, &original) else {
        return;
    };

    assert!(cand.count >= 2 && cand.count <= 3);
    assert!(u64::from(area(cand.bounds)) * 2 <= u64::from(cand.original_area) * 3);

    let mut member_count = 0usize;
    let mut member_area = 0u32;
    for i in 0..3 {
        let r = damage.rects[i];
        let in_mask = (cand.members & (1 << i)) != 0;
        let contained = r.x() >= bounds.x()
            && r.right() <= bounds.right()
            && r.y() >= bounds.y()
            && r.bottom() <= bounds.bottom();
        assert_eq!(in_mask, contained);
        if in_mask {
            member_count += 1;
            member_area += area(r);
        } else {
            assert!(r.intersection(bounds).is_none());
        }
    }
    assert_eq!(cand.count, member_count);
    assert_eq!(cand.original_area, member_area);
    assert_eq!(cand.extra_area, area(bounds) - member_area);
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_physical_damage_coalesce_merges_exact_adjacent_pair() {
    let x: u8 = kani::any();
    let y: u8 = kani::any();
    let w0: u8 = kani::any();
    let w1: u8 = kani::any();
    let h: u8 = kani::any();
    kani::assume(x <= 15 && y <= 15);
    kani::assume((1..=15).contains(&w0) && (1..=15).contains(&w1) && (1..=15).contains(&h));

    let horizontal: bool = kani::any();
    let (a, b, expected) = if horizontal {
        (
            PhysicalRect::new(u16::from(x), u16::from(y), u16::from(w0), u16::from(h)).unwrap(),
            PhysicalRect::new(
                u16::from(x) + u16::from(w0),
                u16::from(y),
                u16::from(w1),
                u16::from(h),
            )
            .unwrap(),
            PhysicalRect::new(
                u16::from(x),
                u16::from(y),
                u16::from(w0) + u16::from(w1),
                u16::from(h),
            )
            .unwrap(),
        )
    } else {
        (
            PhysicalRect::new(u16::from(x), u16::from(y), u16::from(h), u16::from(w0)).unwrap(),
            PhysicalRect::new(
                u16::from(x),
                u16::from(y) + u16::from(w0),
                u16::from(h),
                u16::from(w1),
            )
            .unwrap(),
            PhysicalRect::new(
                u16::from(x),
                u16::from(y),
                u16::from(h),
                u16::from(w0) + u16::from(w1),
            )
            .unwrap(),
        )
    };

    let mut damage = PhysicalDamage {
        rects: [PhysicalRect::EMPTY; DIRTY_PLAN_RECT_CAPACITY],
        len: 2,
    };
    damage.rects[0] = a;
    damage.rects[1] = b;

    damage.coalesce_redraw();
    assert_eq!(damage.as_slice(), &[expected]);
}
