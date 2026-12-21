use super::*;
#[test]
fn page_markers_retarget_the_existing_tweens_without_restarting_same_page_motion() {
    let mut shelf = Shelf::default();
    shelf.present(48, 0);
    shelf.advance(260);
    assert_eq!(shelf.marker_lengths[0], LONG_MARK);
    assert!(shelf.markers_settled());
    let capacity = shelf.plan.grid.capacity();
    shelf.present(48, capacity);
    shelf.advance(80);
    let middle = shelf.marker_lengths;
    assert!(middle[0] > SHORT_MARK && middle[0] < LONG_MARK);
    assert!(middle[1] > SHORT_MARK && middle[1] < LONG_MARK);
    let elapsed = shelf.markers[1].tween.elapsed_ms;
    shelf.present(48, capacity + 1);
    assert_eq!(shelf.markers[1].tween.elapsed_ms, elapsed);
    shelf.present(48, 0);
    assert_eq!(shelf.marker_lengths, middle);
    shelf.advance(260);
    assert_eq!(shelf.marker_lengths[0], LONG_MARK);
    assert_eq!(shelf.marker_lengths[1], SHORT_MARK);
    assert!(shelf.markers_settled());
}

#[test]
fn bounded_grids_reach_every_entry_across_partial_pages() {
    use alloc::collections::{BTreeSet, VecDeque};
    for columns in 1..=4 {
        for rows in 1..=7 {
            let grid = Grid { columns, rows };
            assert!(grid.valid());
            for count in 1..=35 {
                let mut seen = BTreeSet::from([0]);
                let mut queue = VecDeque::from([0]);
                while let Some(selected) = queue.pop_front() {
                    for (horizontal, vertical) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        let next = grid.navigate(selected, count, horizontal, vertical);
                        assert!(next < count);
                        assert!(next - grid.first(next) < grid.capacity());
                        if seen.insert(next) {
                            queue.push_back(next);
                        }
                    }
                }
                assert_eq!(seen.len(), count);
            }
        }
    }
    assert!(
        !Grid {
            columns: 0,
            rows: 1
        }
        .valid()
    );
    assert!(
        !Grid {
            columns: usize::MAX,
            rows: 2
        }
        .valid()
    );
    assert!(
        !Grid {
            columns: 3,
            rows: WINDOW_BUDGET
        }
        .valid()
    );
    let grid = Grid {
        columns: 3,
        rows: 2,
    };
    assert_eq!(grid.navigate(2, 8, 1, 0), 6);
    assert_eq!(grid.navigate(5, 8, 1, 0), 7);
    assert_eq!(grid.navigate(6, 8, -1, 0), 2);
    assert_eq!(grid.navigate(6, 8, 0, -1), 3);
    assert_eq!(grid.navigate(6, 8, 0, 1), 7);
}

#[test]
fn grid_fits_available_bounds_and_retains_landscape_artwork() {
    for width in [424, 560, 720] {
        for height in (190..=1040).step_by(17) {
            for total in 1..=17 {
                let plan = Plan::fit(width, height, total);
                assert!(plan.grid.valid());
                assert!(plan.width() <= width - INSET * 2);
                assert!(
                    plan.card_height * plan.grid.rows as i32 + GAP * (plan.grid.rows as i32 - 1)
                        <= height - INSET * 2 - PAGE_MARK_HEIGHT - PAGE_MARK_GAP
                );
                if plan.card_width >= MIN_CARD_WIDTH {
                    assert!(
                        ((plan.card_width - IMAGE_CHROME_WIDTH) * 3
                            - (plan.card_height - IMAGE_CHROME_HEIGHT) * 4)
                            .abs()
                            < 4
                    );
                }
            }
        }
    }
    assert_eq!(
        Plan::fit(560, 350, 6).grid,
        Grid {
            columns: 3,
            rows: 2
        }
    );
    assert_eq!(Plan::fit(424, 205, 6).grid.rows, 1);
    assert!(Plan::fit(600, 900, 24).grid.rows > 2);
}
