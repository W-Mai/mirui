use super::*;
use crate::test_support::tracked_allocations;

#[test]
fn wire_transitions_round_trip() {
    for &(id, _) in BUILTIN_EASES {
        let easing = wire_easing(id);
        let transition = Transition::tween(123, easing);
        let spec = AnimTransitionSpec::try_from(transition).unwrap();
        assert_eq!(spec.kind_or_ease, id as u8);
        assert_eq!(Transition::try_from(spec), Ok(transition));
    }
    for transition in [
        Transition::immediate(),
        BOUNCY,
        Transition::spring(u16::MAX, Fixed::from_bits(i32::MIN)),
    ] {
        assert_eq!(
            Transition::try_from(AnimTransitionSpec::try_from(transition).unwrap()),
            Ok(transition)
        );
    }
}

#[test]
fn transition_reuses_motion_state_when_redirected() {
    for transition in [SMOOTH, SNAPPY, BOUNCY, INTERACTIVE] {
        let preset = transition.as_spring().unwrap();
        assert!(!transition.is_immediate());
        let mut motion = transition.motion(Fixed::ZERO, 100.into());
        let mut expected = Spring::preset(Fixed::ZERO, 100.into(), preset);
        let allocations = tracked_allocations(|| {
            for _ in 0..6 {
                motion.tick(16);
                expected.tick(16);
            }
            let before = motion.value();
            transition.retarget(&mut motion, (-20).into());
            expected.retarget((-20).into(), Some(preset));
            assert_eq!(motion.value(), before);
            for _ in 0..160 {
                motion.tick(16);
                expected.tick(16);
                assert_eq!(motion.value(), expected.value());
                assert_eq!(motion.is_done(), expected.is_settled());
            }
        });
        assert_eq!(allocations, 0);
        assert!(motion.is_done());
    }
    assert!(
        Transition::from(SpringConfig {
            duration_ms: 0,
            ..SMOOTH.as_spring().unwrap()
        })
        .is_immediate()
    );
}

#[test]
fn tween_configuration_separates_identity_from_running_state() {
    static CUSTOM: Easing = Easing::new(ease::ease_out_cubic);
    let config = TweenConfig::new(300, &ease::OUT_CUBIC);
    let repeated = TweenConfig::new(300, &ease::OUT_CUBIC);
    assert!(config == repeated);
    assert!(config != TweenConfig::new(301, &ease::OUT_CUBIC));
    assert!(config != TweenConfig::new(300, &CUSTOM));
    let mut first = Tween::preset(Fixed::ZERO, Fixed::ONE, config);
    let second = Tween::preset(Fixed::ZERO, Fixed::ONE, repeated);
    first.tick(100);
    assert_ne!(first.value(), second.value());
    assert_eq!(second.elapsed_ms, 0);
}

struct TestMotion(Motion);

impl Component for TestMotion {}

impl MotionComponent for TestMotion {
    fn motion(&self) -> &Motion {
        &self.0
    }

    fn motion_mut(&mut self) -> &mut Motion {
        &mut self.0
    }
}

struct AnimatedValue(Fixed);

impl Component for AnimatedValue {}

#[crate::animate(component = GeneratedMotion)]
fn apply_generated_motion(value: motion!(), target: component!(mut AnimatedValue)) {
    target.0 = value;
}

#[test]
fn typed_motion_step_is_allocation_free() {
    let mut motion = TestMotion(
        Tween::new(
            Fixed::ZERO,
            Fixed::from_int(10),
            100,
            &ease::LINEAR,
            PlayMode::Loop,
        )
        .into(),
    );
    let allocations = tracked_allocations(|| {
        for _ in 0..16 {
            let frame = generated::step_motion(motion.motion_mut(), 16);
            assert!(!frame.done);
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn generated_motion_system_is_allocation_free_after_warmup() {
    let mut world = crate::ecs::World::new();
    world.insert_resource(DeltaTimeMs(16));
    let entity = world.spawn_empty();
    world.insert(entity, AnimatedValue(Fixed::ZERO));
    world.insert(
        entity,
        GeneratedMotion(
            Tween::new(
                Fixed::ZERO,
                Fixed::from_int(10),
                100,
                &ease::LINEAR,
                PlayMode::Loop,
            )
            .into(),
        ),
    );
    let mut scheduler = crate::ecs::SystemScheduler::new();
    scheduler.add(GeneratedMotion::system());
    scheduler.run_all(&mut world).unwrap();

    let allocations = tracked_allocations(|| {
        for _ in 0..8 {
            scheduler.run_all(&mut world).unwrap();
        }
    });

    assert_eq!(allocations, 0);
    assert_ne!(world.get::<AnimatedValue>(entity).unwrap().0, Fixed::ZERO);
}

#[test]
fn generated_motion_system_uses_both_transition_algorithms_and_retires_at_completion() {
    for config in [BOUNCY, TweenConfig::new(300, &ease::OUT_CUBIC).into()] {
        let mut world = crate::ecs::World::new();
        world.insert_resource(DeltaTimeMs(16));
        let entity = world.spawn_empty();
        world.insert(entity, AnimatedValue(Fixed::ZERO));
        let mut expected = config.motion(Fixed::ZERO, Fixed::ONE);
        world.insert(entity, GeneratedMotion(expected));
        let mut scheduler = crate::ecs::SystemScheduler::new();
        scheduler.add(GeneratedMotion::system());
        world.insert(
            entity,
            GeneratedMotion(Tween::ease_to(Fixed::ZERO, Fixed::ONE, 1).into()),
        );
        scheduler.run_all(&mut world).unwrap();
        world.insert(entity, GeneratedMotion(expected));
        expected.tick(16);
        scheduler.run_all(&mut world).unwrap();
        let allocations = tracked_allocations(|| {
            for _ in 0..200 {
                expected.tick(16);
                scheduler.run_all(&mut world).unwrap();
                assert_eq!(
                    world.get::<AnimatedValue>(entity).unwrap().0,
                    expected.value()
                );
                assert_eq!(world.has::<GeneratedMotion>(entity), !expected.is_done());
            }
        });
        assert_eq!(allocations, 0);
        assert!(expected.is_done());
    }
}

#[test]
fn generated_motion_system_removes_completed_motion() {
    let mut world = crate::ecs::World::new();
    world.insert_resource(DeltaTimeMs(16));
    let entity = world.spawn_empty();
    world.insert(entity, AnimatedValue(Fixed::ZERO));
    world.insert(
        entity,
        GeneratedMotion(Tween::ease_to(Fixed::ZERO, Fixed::ONE, 1).into()),
    );
    let mut scheduler = crate::ecs::SystemScheduler::new();
    scheduler.add(GeneratedMotion::system());

    scheduler.run_all(&mut world).unwrap();

    assert_eq!(world.get::<AnimatedValue>(entity).unwrap().0, Fixed::ONE);
    assert!(world.get::<GeneratedMotion>(entity).is_none());
}

#[test]
fn tween_linear_progresses() {
    let mut t = Tween::new(
        Fixed::ZERO,
        Fixed::from_int(100),
        100,
        &ease::LINEAR,
        PlayMode::Once,
    );
    t.tick(50);
    assert!((t.value().to_int() - 50).abs() <= 1);
    assert!(!t.is_finished());
}

#[test]
fn tween_finishes_at_duration() {
    let mut t = Tween::ease_to(Fixed::ZERO, Fixed::from_int(10), 200);
    t.tick(200);
    assert!(t.is_finished());
    assert_eq!(t.value(), Fixed::from_int(10));
}

#[test]
fn tween_loop_wraps() {
    let mut t = Tween::new(
        Fixed::ZERO,
        Fixed::from_int(100),
        100,
        &ease::LINEAR,
        PlayMode::Loop,
    );
    t.tick(150);
    assert!(!t.is_finished());
    assert_eq!(t.elapsed_ms, 50);
}

#[test]
fn tween_pingpong_reverses() {
    let mut t = Tween::new(
        Fixed::ZERO,
        Fixed::from_int(100),
        100,
        &ease::LINEAR,
        PlayMode::PingPong,
    );
    t.tick(100);
    assert_eq!(t.from, Fixed::from_int(100));
    assert_eq!(t.to, Fixed::ZERO);
}

#[test]
fn spring_settles() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::from_int(100), 500, Fixed::ZERO);
    for _ in 0..200 {
        s.tick(16);
    }
    assert!(s.is_settled());
    assert!((s.position.to_int() - 100).abs() <= 1);
}

#[test]
fn spring_retarget_preserves_velocity() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::from_int(100), 300, Fixed::ZERO);
    for _ in 0..10 {
        s.tick(16);
    }
    let vel_before = s.velocity;
    s.retarget(Fixed::from_int(50), None);
    assert_eq!(s.velocity, vel_before);
    assert_eq!(s.target, Fixed::from_int(50));
}

#[test]
fn spring_with_bounce_overshoots() {
    let mut s = Spring::new(
        Fixed::ZERO,
        Fixed::from_int(100),
        500,
        Fixed::from_ratio(25, 32),
    );
    let mut max_pos = Fixed::ZERO;
    for _ in 0..200 {
        s.tick(16);
        if s.position > max_pos {
            max_pos = s.position;
        }
    }
    assert!(
        max_pos.to_int() > 100,
        "bouncy spring should overshoot: max={}",
        max_pos.to_int()
    );
}

#[test]
fn bouncy_motion_completes_its_overshoot_before_settling() {
    for dt in [8, 16, 17, 33] {
        let mut motion: Motion =
            Spring::preset(Fixed::ZERO, Fixed::ONE, BOUNCY.as_spring().unwrap()).into();
        let mut peak = Fixed::ZERO;
        for _ in 0..1000 {
            motion.tick(dt);
            peak = peak.max(motion.value());
            if motion.is_done() {
                break;
            }
        }
        assert!(
            peak > Fixed::ONE + Fixed::from_ratio(1, 64),
            "dt={dt}, peak={peak}"
        );
        assert!(motion.is_done());
    }
}

#[test]
fn settled_motion_stays_at_rest_until_retargeted() {
    for target in [Fixed::ONE, Fixed::from_int(400), Fixed::from_int(-37)] {
        let mut spring = Spring::preset(Fixed::ZERO, target, BOUNCY.as_spring().unwrap());
        for _ in 0..1000 {
            spring.tick(16);
            if spring.is_settled() {
                break;
            }
        }
        assert!(spring.is_settled());
        for _ in 0..120 {
            spring.tick(16);
            assert!(spring.is_settled());
            assert_eq!(spring.value(), target);
            assert_eq!(spring.velocity, Fixed::ZERO);
        }
        spring.retarget(Fixed::ZERO, None);
        assert!(!spring.is_settled());
    }
}

#[test]
fn spring_200ms_settles_quickly() {
    let mut s = Spring::new(Fixed::ZERO, Fixed::from_int(14), 200, Fixed::ZERO);
    let mut elapsed = 0u32;
    while !s.is_settled() && elapsed < 1000 {
        s.tick(16);
        elapsed += 16;
    }
    assert!(
        elapsed < 350,
        "200ms spring should settle in < 350ms, took {elapsed}ms"
    );
}

#[test]
fn motion_tween_works() {
    let mut m: Motion = Tween::ease_to(Fixed::ZERO, Fixed::from_int(50), 100).into();
    m.tick(100);
    assert!(m.is_done());
    assert_eq!(m.value().to_int(), 50);
}

#[test]
fn motion_spring_works() {
    let mut m: Motion = Spring::preset(
        Fixed::ZERO,
        Fixed::from_int(80),
        SMOOTH.as_spring().unwrap(),
    )
    .into();
    for _ in 0..200 {
        m.tick(16);
    }
    assert!(m.is_done());
    assert!((m.value().to_int() - 80).abs() <= 1);
}
