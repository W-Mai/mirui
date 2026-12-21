use super::*;

#[test]
fn projections_preserve_every_gesture_field_and_target_generation() {
    let target = Entity {
        id: 7,
        generation: 3,
    };
    let x = Fixed::from_int(1);
    let y = Fixed::from_int(2);

    fn round_trip<P>(payload: P, target: Entity)
    where
        P: GesturePayload + Into<GestureEvent> + Copy + PartialEq + core::fmt::Debug,
    {
        let carrier = payload.into();
        assert_eq!(carrier.target(), target);
        assert_eq!(P::project(&carrier), Some(payload));
    }

    round_trip(Tap { x, y, target }, target);
    round_trip(LongPress { x, y, target }, target);
    round_trip(DragStart { x, y, target }, target);
    round_trip(
        DragMove {
            x,
            y,
            dx: -x,
            dy: -y,
            target,
        },
        target,
    );
    round_trip(
        DragEnd {
            x,
            y,
            vx: -y,
            vy: -x,
            target,
        },
        target,
    );
    round_trip(DragCancel { x, y, target }, target);
    round_trip(
        Pinch {
            x,
            y,
            scale_delta: Fixed64::from_int(3),
            target,
        },
        target,
    );
    round_trip(
        Rotate {
            x,
            y,
            angle: -y,
            target,
        },
        target,
    );

    assert!(Rotate::project(&GestureEvent::from(Tap { x, y, target })).is_none());
    assert!(
        Tap::project(&GestureEvent::from(Rotate {
            x,
            y,
            angle: y,
            target
        }))
        .is_none()
    );
}

#[test]
fn tap_options_reject_zero_and_overflow_without_narrowing() {
    assert_eq!(Tap::EVENT.options().count(), None);
    for count in [1, 2, 255] {
        assert_eq!(
            Tap::EVENT.configure((count,)).unwrap().options().count(),
            Some(u8::try_from(count).unwrap())
        );
    }
    for count in [0, 256, u32::MAX] {
        assert_eq!(TapOptions::new(count), Err(TapCountError { count }));
        assert!(matches!(Tap::EVENT.configure((count,)), Err(error) if error.count == count));
    }
    assert_eq!(core::mem::size_of::<EventKey<Tap>>(), 1);
    assert_eq!(core::mem::size_of::<EventKey<Rotate>>(), 0);
}

#[test]
fn component_selectors_reuse_payload_contracts() {
    struct Node;
    impl Component for Node {}

    fn tap(_: EventKey<Tap>) {}
    fn rotate(_: EventKey<Rotate>) {}

    tap(Node::Tap);
    rotate(Node::Rotate);
    assert_eq!(Node::Tap.options().count(), None);
}

#[test]
fn default_and_explicit_single_tap_are_distinct_selectors() {
    let any = Tap::EVENT.options();
    let single = TapOptions::new(1).unwrap();
    assert_ne!(any, single);
    for count in 1..=255 {
        assert!(Tap::matches_options(any, count));
        assert_eq!(Tap::matches_options(single, count), count == 1);
        assert!(Rotate::matches_options((), count));
    }
    assert!(!any.matches(0));
}
