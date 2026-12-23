use super::*;

fn contains(rects: &[Rect], x: i32, y: i32) -> bool {
    rects
        .iter()
        .any(|rect| rect.intersect(&Rect::new(x, y, 1, 1)).is_some())
}

fn disjoint(rects: &[Rect]) {
    for (index, rect) in rects.iter().enumerate() {
        assert!(
            rects[index + 1..]
                .iter()
                .all(|other| rect.intersect(other).is_none())
        );
    }
}

#[test]
fn rectangular_union_matches_exact_coverage_cost() {
    for aw in 1..5 {
        for ah in 1..5 {
            let a = Rect::new(-1, -2, aw, ah);
            for bx in -5..6 {
                for by in -6..5 {
                    for bw in 1..5 {
                        for bh in 1..5 {
                            let b = Rect::new(bx, by, bw, bh);
                            let exact = merge_cost(a, b) == 0;
                            assert_eq!(forms_rectangle(a, b), exact, "{a:?}, {b:?}");
                            assert_eq!(forms_rectangle(b, a), exact, "{b:?}, {a:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn inline_overflow_preserves_every_input_pixel_with_bounded_storage() {
    for capacity in [1, 2, 8] {
        let check = |rects: &[Rect], inputs: &[Rect]| {
            assert!(rects.len() <= capacity);
            for y in -5..20 {
                for x in -5..20 {
                    if contains(inputs, x, y) {
                        assert!(contains(rects, x, y));
                    }
                }
            }
        };
        let mut one = RegionSet::<1>::new();
        let mut two = RegionSet::<2>::new();
        let mut eight = RegionSet::<8>::new();
        let inputs: Vec<_> = (0..20)
            .map(|i| Rect::new(i % 11 - 4, (i * 3) % 17 - 4, 2, 3))
            .collect();
        for (index, rect) in inputs.iter().copied().enumerate() {
            let set = match capacity {
                1 => {
                    one.insert(rect);
                    one.as_slice()
                }
                2 => {
                    two.insert(rect);
                    two.as_slice()
                }
                _ => {
                    eight.insert(rect);
                    eight.as_slice()
                }
            };
            check(set, &inputs[..=index]);
        }
    }
}

#[test]
fn crossing_regions_preserve_the_union_without_overlapping_draws() {
    for x in -3..4 {
        for y in -3..4 {
            let original = [Rect::new(0, 0, 5, 2), Rect::new(x, y, 2, 5)];
            for reverse in [false, true] {
                let mut input = original.to_vec();
                if reverse {
                    input.reverse();
                }
                let mut output = Vec::with_capacity(8);
                normalize(&mut input, &mut output);
                disjoint(&output);
                for py in -4..10 {
                    for px in -4..10 {
                        assert_eq!(contains(&original, px, py), contains(&output, px, py));
                    }
                }
            }
        }
    }
}

#[test]
fn capacity_degradation_is_bounded_and_never_loses_pixels() {
    let original = [
        Rect::new(0, 0, 9, 2),
        Rect::new(3, -2, 2, 7),
        Rect::new(20, 0, 2, 2),
    ];
    for capacity in 1..8 {
        let mut input = original.to_vec();
        let mut output = Vec::with_capacity(capacity);
        assert_eq!(
            crate::test_support::tracked_allocations(|| normalize(&mut input, &mut output)),
            0
        );
        assert!(output.len() <= capacity);
        assert_eq!(output.capacity(), capacity);
        disjoint(&output);
        for y in -3..6 {
            for x in -1..23 {
                if contains(&original, x, y) {
                    assert!(contains(&output, x, y));
                }
            }
        }
        for rotation in 0..original.len() {
            for reverse in [false, true] {
                let mut reordered = original.to_vec();
                reordered.rotate_left(rotation);
                if reverse {
                    reordered.reverse();
                }
                let mut actual = Vec::with_capacity(capacity);
                normalize(&mut reordered, &mut actual);
                assert_eq!(actual, output);
            }
        }
    }
}

fn area(rect: Rect) -> u64 {
    let (x0, y0, x1, y1) = rect.pixel_bounds();
    super::math::rect_area_i32(x0, y0, x1, y1)
}

#[test]
fn translated_outlines_keep_four_disjoint_bands() {
    for (dx, dy, expected_area) in [(1, 0, 880), (0, 1, 980)] {
        let mut input = Vec::with_capacity(8);
        for (x, y) in [(0, 0), (dx, dy)] {
            input.extend([
                Rect::new(x, y, 120, 2),
                Rect::new(x, y + 68, 120, 2),
                Rect::new(x, y + 2, 2, 66),
                Rect::new(x + 118, y + 2, 2, 66),
            ]);
        }
        let mut output = Vec::with_capacity(8);
        normalize(&mut input, &mut output);
        assert_eq!(output.len(), 4);
        assert_eq!(output.iter().copied().map(area).sum::<u64>(), expected_area);
        disjoint(&output);
    }
}
