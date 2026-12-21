use super::*;
use crate::types::{PhysicalRect, Viewport};

#[test]
fn bounding_redraw_preserves_damage_coverage_without_promoting_idle_frames() {
    use crate::surface::RedrawStrategy::{Adaptive, BoundingBox};
    let viewport = Viewport::new(48, 32, Fixed::ONE);
    let mut plan =
        DirtyRegions::with_rect_capacity(super::super::render_system::DIRTY_PLAN_RECT_CAPACITY);
    assert!(
        plan.physical_redraw(viewport, false, BoundingBox)
            .as_slice()
            .is_empty()
    );
    plan.mark(Rect::new(1, 2, 2, 2));
    plan.mark(Rect::new(40, 24, 4, 4));
    let original = plan.rects.clone();
    assert_eq!(
        plan.physical_redraw(viewport, false, Adaptive)
            .as_slice()
            .len(),
        2
    );
    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..8 {
            let bounding = plan.physical_redraw(viewport, false, BoundingBox);
            assert_eq!(
                bounding.as_slice(),
                &[PhysicalRect::new(1, 2, 43, 26).unwrap()]
            );
            assert_eq!(plan.rects, original);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(
        plan.physical_redraw(viewport, true, BoundingBox).as_slice(),
        &[PhysicalRect::from_size(48, 32)]
    );
    plan.clear();
    plan.mark(Rect::new(60, 50, 2, 2));
    assert!(
        plan.physical_redraw(viewport, false, BoundingBox)
            .as_slice()
            .is_empty()
    );
}

#[test]
fn physical_damage_is_disjoint_covers_quantized_edges_and_reuses_scratch() {
    let mut plan =
        DirtyRegions::with_rect_capacity(super::super::render_system::DIRTY_PLAN_RECT_CAPACITY);
    plan.rects.extend_from_slice(&[
        Rect::new(1, 1, 6, 2),
        Rect::new(7, 2, 3, 9),
        Rect::new(1, 10, 8, 2),
        Rect::new(1, 1, 2, 11),
    ]);
    let logical = plan.rects.clone();
    for scale in [Fixed::from_ratio(229, 256), Fixed::from_ratio(3, 2)] {
        let viewport = Viewport::new(23, 21, scale);
        let allocations = crate::test_support::tracked_allocations(|| {
            for _ in 0..8 {
                let physical =
                    plan.physical_redraw(viewport, false, crate::surface::RedrawStrategy::Adaptive);
                for (i, rect) in physical.as_slice().iter().enumerate() {
                    assert!(
                        physical.as_slice()[i + 1..]
                            .iter()
                            .all(|other| rect.intersection(*other).is_none())
                    );
                }
                for input in &logical {
                    if let Some(input) = viewport.physical_rect(*input) {
                        for y in input.y()..input.bottom() {
                            for x in input.x()..input.right() {
                                let pixel = PhysicalRect::new(x, y, 1, 1).unwrap();
                                assert!(
                                    physical
                                        .as_slice()
                                        .iter()
                                        .any(|rect| rect.intersection(pixel).is_some())
                                );
                            }
                        }
                    }
                }
                assert_eq!(plan.rects, logical);
            }
        });
        assert_eq!(allocations, 0);
        assert_eq!(
            plan.physical_redraw(viewport, true, crate::surface::RedrawStrategy::Adaptive)
                .as_slice(),
            &[PhysicalRect::from_size(23, 21)]
        );
    }
}
