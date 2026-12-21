use super::*;

const TARGET: Entity = Entity {
    id: 1,
    generation: 0,
};

fn bounds() -> ScrollBounds {
    ScrollBounds {
        viewport_width: 100.into(),
        viewport_height: 100.into(),
        max_x: 200.into(),
        max_y: 200.into(),
        ..ScrollBounds::default()
    }
}

fn feed(
    motion: &mut ScrollMotion,
    offset: (Fixed, Fixed),
    delta: (Fixed, Fixed),
    driver: Driver,
    now: u32,
) -> (Fixed, Fixed) {
    let next = displace(offset, delta, bounds(), true);
    motion.record(TARGET, (next.0 - offset.0, next.1 - offset.1), driver, now);
    next
}

#[test]
fn equal_content_motion_has_equal_release_trajectories_for_both_drivers() {
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for horizontal in [false, true] {
                for direction in [-1, 1] {
                    for approach in [0, 24] {
                        let initial = if direction < 0 {
                            approach
                        } else {
                            200 - approach
                        };
                        let mut pointer = ScrollMotion::default();
                        let mut stream = ScrollMotion::default();
                        pointer.begin_pointer(TARGET, 0);
                        let mut p = (Fixed::from_int(initial), Fixed::from_int(initial));
                        let mut s = p;
                        let delta = if horizontal {
                            (Fixed::from_int(8 * direction), Fixed::ZERO)
                        } else {
                            (Fixed::ZERO, Fixed::from_int(8 * direction))
                        };
                        for now in [8, 16, 24, 32, 40, 48] {
                            p = feed(&mut pointer, p, delta, Driver::Pointer, now);
                            s = feed(&mut stream, s, delta, Driver::Stream, now);
                            assert_eq!(p, s);
                        }
                        pointer.release(p, bounds(), 48);
                        stream.release(s, bounds(), 80);
                        let (p_axis, s_axis) = if horizontal {
                            (pointer.x.as_ref(), stream.x.as_ref())
                        } else {
                            (pointer.y.as_ref(), stream.y.as_ref())
                        };
                        assert_eq!(p_axis.unwrap().velocity(), s_axis.unwrap().velocity());
                        assert_ne!(p_axis.unwrap().velocity(), Fixed::ZERO);
                        for frame in 0..400 {
                            p = pointer.tick(p, 8, bounds(), true, 56 + frame * 8);
                            s = stream.tick(s, 8, bounds(), true, 88 + frame * 8);
                            assert_eq!(p, s);
                        }
                        assert!(pointer.target_entity.is_none());
                        assert!(stream.target_entity.is_none());
                    }
                }
            }
        }),
        0
    );
}

#[test]
fn continuous_input_remains_in_control_through_outward_and_reverse_motion() {
    for driver in [Driver::Pointer, Driver::Stream] {
        let mut motion = ScrollMotion::default();
        if driver == Driver::Pointer {
            motion.begin_pointer(TARGET, 0);
        }
        let mut offset = (Fixed::ZERO, Fixed::ZERO);
        for sample in 1..65 {
            let direction = if sample <= 32 { -1 } else { 1 };
            let delta = (Fixed::ZERO, Fixed::from_ratio(direction, 4));
            let next = feed(&mut motion, offset, delta, driver, sample * 8);
            assert!((next.1 - offset.1) * direction > Fixed::ZERO);
            assert!(motion.x.is_none());
            assert!(motion.y.is_none());
            assert_eq!(motion.tick(next, 8, bounds(), true, sample * 8 + 7), next);
            offset = next;
        }
    }
}

#[test]
fn a_gap_in_event_delivery_does_not_release_an_active_stream() {
    let mut motion = ScrollMotion::default();
    let mut offset = (Fixed::ZERO, Fixed::ZERO);
    for now in [0, 8, 16, 24] {
        offset = feed(
            &mut motion,
            offset,
            (Fixed::ZERO, (-4).into()),
            Driver::Stream,
            now,
        );
    }
    assert_eq!(motion.tick(offset, 16, bounds(), true, 40), offset);
    offset = feed(
        &mut motion,
        offset,
        (Fixed::ZERO, (-4).into()),
        Driver::Stream,
        48,
    );
    assert_eq!(motion.tick(offset, 16, bounds(), true, 64), offset);
    assert!(motion.has_stream());
    motion.tick(offset, 16, bounds(), true, 128);
    assert!(!motion.has_stream());
    assert!(motion.y.is_some());
}

#[test]
fn new_input_takes_over_at_the_current_animated_position() {
    for driver in [Driver::Pointer, Driver::Stream] {
        let mut motion = ScrollMotion::default();
        if driver == Driver::Pointer {
            motion.begin_pointer(TARGET, 0);
        }
        let mut offset = (Fixed::ZERO, Fixed::ZERO);
        for now in [8, 16, 24, 32, 40, 48] {
            offset = feed(&mut motion, offset, (Fixed::ZERO, (-8).into()), driver, now);
        }
        motion.release(offset, bounds(), 48);
        offset = motion.tick(offset, 8, bounds(), true, 56);
        assert!(motion.y.is_some());
        let next = feed(&mut motion, offset, (Fixed::ZERO, 4.into()), driver, 64);
        assert_eq!(next, (offset.0, offset.1 + Fixed::from_int(4)));
        assert!(motion.y.is_none());
        assert_eq!(motion.tick(next, 8, bounds(), true, 65), next);
        let next = feed(&mut motion, next, (Fixed::ZERO, 4.into()), driver, 72);
        motion.release(next, bounds(), 72);
        assert!(motion.y.unwrap().velocity() > Fixed::ZERO);
    }
}

#[test]
fn elastic_displacement_only_stretches_axes_with_overflow() {
    let zero = (Fixed::ZERO, Fixed::ZERO);
    for delta in [-24, 24] {
        let movement = (delta.into(), delta.into());
        for (max_x, max_y) in [(0, 0), (0, 200), (200, 0), (200, 200)] {
            let bounds = ScrollBounds {
                max_x: max_x.into(),
                max_y: max_y.into(),
                ..bounds()
            };
            let next = displace(zero, movement, bounds, true);
            assert_eq!(next.0 == Fixed::ZERO, max_x == 0);
            assert_eq!(next.1 == Fixed::ZERO, max_y == 0);
        }
    }
}

#[test]
fn losing_one_scroll_range_stops_only_that_axis_during_input_or_rebound() {
    for driver in [Driver::Pointer, Driver::Stream] {
        for released in [false, true] {
            let mut motion = ScrollMotion::default();
            let mut offset = (Fixed::ZERO, Fixed::ZERO);
            for now in [8, 16, 24] {
                offset = feed(&mut motion, offset, ((-8).into(), (-8).into()), driver, now);
            }
            if released {
                motion.release(offset, bounds(), 24);
            }
            let vertical = ScrollBounds {
                max_x: Fixed::ZERO,
                ..bounds()
            };
            let next = motion.tick(offset, 8, vertical, true, 25);
            assert_eq!(next.0, Fixed::ZERO);
            assert!(motion.x.is_none());
            assert!(next.1 < Fixed::ZERO);
        }
    }
}

#[test]
fn disabling_elastic_clamps_active_input_and_released_motion_to_new_bounds() {
    for driver in [Driver::Pointer, Driver::Stream] {
        for released in [false, true] {
            let mut motion = ScrollMotion::default();
            if driver == Driver::Pointer {
                motion.begin_pointer(TARGET, 0);
            }
            let mut offset = (200.into(), 200.into());
            for now in [8, 16, 24, 32, 40, 48] {
                offset = feed(&mut motion, offset, (8.into(), 8.into()), driver, now);
            }
            if released {
                motion.release(offset, bounds(), 48);
            }
            for extent in [100, 0] {
                let bounds = ScrollBounds {
                    max_x: extent.into(),
                    max_y: extent.into(),
                    ..bounds()
                };
                offset = motion.tick(offset, 8, bounds, false, 49);
                assert_eq!(offset, (extent.into(), extent.into()));
            }
        }
    }
}
