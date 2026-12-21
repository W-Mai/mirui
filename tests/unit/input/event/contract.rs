use super::*;
use core::mem::size_of;

struct Notice;
impl Event for Notice {
    type Route = AppNotification;
    type Source = AppSource;
    type Options = ();
}

#[derive(Clone, Copy)]
struct Options(u8);

impl EventOptions for Options {
    type Arguments = u32;
    type Error = ();
    const DEFAULT: Self = Self(1);

    fn from_arguments(count: u32) -> Result<Self, Self::Error> {
        match u8::try_from(count) {
            Ok(count) if count != 0 => Ok(Self(count)),
            _ => Err(()),
        }
    }
}

struct Configured;
impl Event for Configured {
    type Route = EntityBubble;
    type Source = EntitySource;
    type Options = Options;
}

#[test]
fn selectors_only_store_validated_options_without_owning_the_payload() {
    fn requires_copy<T: Copy>(_: T) {}
    requires_copy(Notice::EVENT);
    requires_copy(Configured::EVENT);
    assert_eq!(size_of::<EventKey<Notice>>(), 0);
    assert_eq!(size_of::<EventKey<Configured>>(), size_of::<Options>());
    assert_eq!(Configured::EVENT.options().0, 1);
    assert_eq!(Configured::EVENT.configure(255).unwrap().options().0, 255);
    for invalid in [0, 256, u32::MAX] {
        assert!(Configured::EVENT.configure(invalid).is_err());
    }
}

#[test]
fn result_policy_follows_the_route() {
    assert_eq!(
        <() as EventResult<EntityBubble>>::into_decision(()),
        BubbleControl::Prevent
    );
    assert_eq!(
        <bool as EventResult<InputFallback>>::into_decision(false),
        BubbleControl::Allow
    );
    assert_eq!(
        <bool as EventResult<EntityBubble>>::into_decision(true),
        BubbleControl::Prevent
    );
    assert_eq!(
        <BubbleControl as EventResult<InputFallback>>::into_decision(BubbleControl::Allow),
        BubbleControl::Allow
    );
    <() as EventResult<EntityNotification>>::into_decision(());
    <() as EventResult<AppNotification>>::into_decision(());
}

#[test]
fn install_handler_supports_input_notification_events() {
    use alloc::rc::Rc;
    use core::cell::Cell;

    struct InputPing(u32);
    impl Event for InputPing {
        type Route = InputNotification;
        type Source = InputSource;
        type Options = ();
    }

    let mut world = World::new();
    let entity = world.spawn_empty();
    let seen = Rc::new(Cell::new(0u32));
    let seen_cb = Rc::clone(&seen);
    let handler = crate::api::EventHandler {
        name: "test::InputPing",
        capacity: None,
        run: Rc::new(move |_world, target, event, _commands| {
            assert_eq!(target, entity);
            let ping = event.downcast_ref::<InputPing>().expect("InputPing");
            seen_cb.set(ping.0);
            true
        }),
        construct: None,
    };
    assert!(
        <InputSource as EventSource<InputNotification>>::__install_handler(
            &mut world,
            entity,
            InputPing::EVENT,
            handler,
        )
    );
    super::super::runtime::input_notice(&mut world, entity, &InputPing(42)).unwrap();
    assert_eq!(seen.get(), 42);
}
