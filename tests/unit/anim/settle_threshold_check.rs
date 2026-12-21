use super::*;

#[test]
fn small_springs_settle_after_repeated_direction_changes() {
    for config in [INTERACTIVE, SMOOTH, BOUNCY] {
        for dt in [1, 8, 16, 33] {
            for target in [Fixed::ONE, -Fixed::ONE, Fixed::from_ratio(1, 16)] {
                let mut spring = Spring::preset(Fixed::ZERO, target, config.as_spring().unwrap());
                for _ in 0..(8000 / dt) {
                    spring.tick(dt);
                    if (spring.position - target).abs() < Fixed::from_ratio(1, 32) {
                        break;
                    }
                }
                let position = spring.precise_position();
                let velocity = spring.precise_velocity();
                spring.retarget(Fixed::ZERO, None);
                spring.retarget(target, None);
                assert_eq!(spring.precise_position(), position);
                assert_eq!(spring.precise_velocity(), velocity);
                for _ in 0..(8000 / dt) {
                    if spring.is_settled() {
                        break;
                    }
                    spring.tick(dt);
                }
                assert!(
                    spring.is_settled(),
                    "dt={dt}, target={target}, position={}",
                    spring.position
                );
                assert_eq!(spring.value(), target);
            }
        }
    }
}

#[test]
fn explicit_spring_state_writes_override_retained_integration() {
    let mut spring = Spring::preset(Fixed::ZERO, Fixed::ONE, SMOOTH.as_spring().unwrap());
    spring.tick(16);
    spring.position = Fixed::from_int(10);
    spring.velocity = Fixed::from_int(-3);
    let mut expected = Spring::preset(spring.position, spring.target, SMOOTH.as_spring().unwrap())
        .with_velocity(spring.velocity);
    spring.tick(16);
    expected.tick(16);
    assert_eq!(spring.precise_position(), expected.precise_position());
    assert_eq!(spring.precise_velocity(), expected.precise_velocity());
    spring.set_velocity(Fixed::ZERO);
    assert_eq!(spring.precise_velocity(), Fixed64::ZERO);
}

#[test]
fn spring_on_normalized_range_produces_intermediate_frames() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::ONE, 250, Fixed::ZERO);
    let mut samples = alloc::vec::Vec::new();
    for _ in 0..30 {
        samples.push(s.value().to_f32());
        s.tick(16);
    }
    let unique: alloc::collections::BTreeSet<_> =
        samples.iter().map(|f| (f * 1000.0) as i32).collect();
    assert!(
        unique.len() >= 8,
        "expected >=8 distinct frames, got {}: {:?}",
        unique.len(),
        samples
    );
}

#[test]
fn spring_zero_amplitude_settles_immediately() {
    let s = Spring::new(Fixed::from_int(50), Fixed::from_int(50), 250, Fixed::ZERO);
    assert!(s.is_settled());
    assert_eq!(s.value(), Fixed::from_int(50));
}

#[test]
fn retarget_resets_origin_to_current_position() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::from_int(100), 300, Fixed::ZERO);
    for _ in 0..6 {
        s.tick(16);
    }
    let mid = s.position;
    assert!(mid > Fixed::ZERO && mid < Fixed::from_int(100));
    s.retarget(Fixed::from_int(20), None);
    assert_eq!(s.origin, mid);
    for _ in 0..200 {
        s.tick(16);
    }
    assert!(s.is_settled());
    assert!((s.position - Fixed::from_int(20)).abs() < Fixed::ONE);
}

#[test]
fn retarget_with_same_target_is_idempotent() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::from_int(100), 300, Fixed::ZERO);
    for _ in 0..6 {
        s.tick(16);
    }
    let origin_before = s.origin;
    let position_before = s.position;
    let velocity_before = s.velocity;
    s.retarget(Fixed::from_int(100), None);
    assert_eq!(s.origin, origin_before);
    assert_eq!(s.position, position_before);
    assert_eq!(s.velocity, velocity_before);
    assert_eq!(s.target, Fixed::from_int(100));
}

#[test]
fn boundary_rebound_settles_under_repeated_retarget() {
    let mut s = Spring::preset(
        Fixed::from_int(-10),
        Fixed::from_int(-50),
        crate::anim::SMOOTH.as_spring().unwrap(),
    )
    .with_velocity(Fixed::from_int(-5));
    let mut elapsed = 0u32;
    while !s.is_settled() && elapsed < 5000 {
        s.tick(16);
        if s.position < Fixed::ZERO {
            s.retarget(Fixed::ZERO, Some(crate::anim::SMOOTH.as_spring().unwrap()));
        }
        elapsed += 16;
    }
    assert!(s.is_settled(), "spring stalled at position={}", s.position);
    assert!(
        (s.position - Fixed::ZERO).abs() < Fixed::from_int(2),
        "settled too far from zero: position={}",
        s.position
    );
}

/// Stress: 1000 randomised (from, to, duration, bounce) springs
/// must converge near the target within 3 × duration without
/// going NaN or oscillating unboundedly. Catches integration
/// blow-ups (sub-step too coarse for ω·dt < 2) and any future
/// stiffness/damping table regression. Only excludes the
/// documented unstable bounce ≥ 0.8 region.
///
/// "Convergence" here is a physics check, not the is_settled()
/// API: |position − target| ≤ 5% of |target − origin| with at
/// least Fixed::ONE floor (so unit spans don't zero-out the
/// tolerance). Tighter than is_settled()'s velocity check on
/// purpose — we want to catch divergence, not API thresholds.
#[test]
fn spring_settle_stress_1000() {
    let mut seed: u32 = 0x9e3779b9;
    let mut rand = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };

    let mut failures: alloc::vec::Vec<(usize, i32, i32, u16, i32, i32)> = alloc::vec::Vec::new();
    for i in 0..1000 {
        let from = ((rand() as i32) % 1000) - 500;
        let to = {
            let mut t = ((rand() as i32) % 1000) - 500;
            if t == from {
                t += 1;
            }
            t
        };
        let duration = 100u16 + ((rand() % 1901) as u16);
        // bounce ∈ [0, 0.7] — bounce ≥ 0.8 known to ring forever.
        let bounce_raw = (rand() % 180) as i32;
        let bounce = Fixed::from_ratio(bounce_raw, 256);

        let mut sp = Spring::new(Fixed::from_int(from), Fixed::from_int(to), duration, bounce);
        let budget_ms = (duration as u32 * 3).max(500);
        let mut elapsed = 0u32;
        while elapsed < budget_ms {
            sp.tick(16);
            elapsed += 16;
        }

        let span = (to - from).abs().max(1);
        let tol = (span / 20).max(1);
        let err = (sp.position.to_int() - to).abs();
        if err > tol {
            failures.push((i, from, to, duration, bounce_raw, sp.position.to_int()));
        }
    }
    assert!(
        failures.is_empty(),
        "{}/1000 springs diverged: first 5 = {:?}",
        failures.len(),
        &failures[..failures.len().min(5)],
    );
}

#[test]
fn frame_clock_publishes_bounded_steps_before_other_systems_without_allocating() {
    use crate::ecs::MonoClock;
    use core::sync::atomic::{AtomicU64, Ordering};

    static T_NS: AtomicU64 = AtomicU64::new(0);
    fn clock() -> u64 {
        T_NS.load(Ordering::Relaxed)
    }
    #[derive(Default)]
    struct Seen {
        dt: u16,
        callbacks: usize,
    }
    fn observe(world: &mut crate::ecs::World) -> Result<(), crate::ecs::CommandError> {
        let dt = world.resource::<DeltaTimeMs>().unwrap().0;
        world.resource_mut::<Seen>().unwrap().dt = dt;
        Ok(())
    }
    fn completed(world: &mut crate::ecs::World) {
        world.resource_mut::<Seen>().unwrap().callbacks += 1;
    }

    let mut world = crate::ecs::World::new();
    world.insert_resource(Seen::default());
    world.set_callback_observer(completed);
    let mut scheduler = crate::ecs::SystemScheduler::new();
    scheduler.add(crate::ecs::System::new(
        "observe",
        crate::ecs::SystemSlot::Normal.priority(),
        observe,
    ));
    scheduler.add(sync_delta_time_ms::system());
    scheduler.run_all(&mut world).unwrap();
    assert_eq!(world.resource::<Seen>().unwrap().dt, 16);
    let delta_address = world.resource::<DeltaTimeMs>().unwrap() as *const _;
    T_NS.store(0, Ordering::Relaxed);
    world.insert_resource(MonoClock::new(clock));
    for (now, expected) in [
        (16_900_000, 16),
        (30_000_000_000, MAX_FRAME_DT_MS),
        (30_001_000_000, 1),
        (0, 1),
        (0, 1),
        (999_999, 1),
    ] {
        T_NS.store(now, Ordering::Relaxed);
        let callbacks = world.resource::<Seen>().unwrap().callbacks;
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                scheduler.run_all(&mut world).unwrap();
            }),
            0,
        );
        assert_eq!(world.resource::<Seen>().unwrap().dt, expected);
        assert_eq!(world.resource::<Seen>().unwrap().callbacks, callbacks + 2);
        assert_eq!(world.resource::<MonoClock>().unwrap().last_ns, now);
        assert_eq!(
            world.resource::<DeltaTimeMs>().unwrap() as *const _,
            delta_address,
        );
    }
    world.remove_resource::<MonoClock>();
    scheduler.run_all(&mut world).unwrap();
    assert_eq!(world.resource::<Seen>().unwrap().dt, 16);
}

#[test]
fn spring_survives_huge_dt() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::ONE, 250, Fixed::ZERO);
    s.tick(u16::MAX);
    assert!(s.position.to_int().abs() < 100, "huge dt must not blow up");
    for _ in 0..200 {
        s.tick(16);
    }
    assert!((s.value() - Fixed::ONE).abs() < Fixed::ONE / Fixed::from_int(20));
}
