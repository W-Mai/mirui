use super::*;
use crate::app::App;
use crate::ecs::SystemScheduler;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::surface::CursorIcon;
use crate::ui::Hidden;

#[derive(Default)]
struct DisclosureLog {
    states: alloc::vec::Vec<bool>,
}

#[crate::event]
fn on_disclosure_toggled(ev: event!(Toggled), log: res!(mut DisclosureLog)) {
    log.states.push(ev.open);
}

#[test]
fn disclosure_chevron_animates_via_property_animation_pool_and_respects_reduced_motion() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Disclosure::const_new("Section"));
    world.insert(entity, ComputedRect(Rect::new(0, 0, 200, 28)));

    let change = set_disclosure_open(&mut world, entity, true).unwrap();
    assert_eq!(change, PropertyChange::Layout);
    assert!(world.get::<Disclosure>(entity).unwrap().open);

    let mut scheduler = SystemScheduler::new();
    scheduler.add(PropertyAnimationPool::system());
    scheduler.run_all(&mut world).unwrap();

    let deg = world
        .get::<DisclosurePresentation>(entity)
        .unwrap()
        .chevron_deg;
    assert!(
        deg > Fixed::ZERO && deg < Fixed::from_int(90),
        "expected intermediate animated chevron rotation, got {deg:?}"
    );

    // without_animation snaps immediately.
    crate::anim::without_animation(|| set_disclosure_open(&mut world, entity, false));
    assert_eq!(
        world
            .get::<DisclosurePresentation>(entity)
            .unwrap()
            .chevron_deg,
        Fixed::ZERO
    );

    // MotionPolicy::Reduced snaps immediately to 90 degrees.
    world.insert_resource(crate::anim::MotionPolicy::Reduced);
    set_disclosure_open(&mut world, entity, true);
    assert_eq!(
        world
            .get::<DisclosurePresentation>(entity)
            .unwrap()
            .chevron_deg,
        Fixed::from_int(90)
    );
}

#[test]
fn disclosure_recursive_nesting_preserves_inner_collapsed_state_and_cursor() {
    let mut app = App::headless(260, 240);
    app.world.insert_resource(DisclosureLog::default());
    let root = app.spawn_root().id();

    // Outer starts open, inner starts closed with a grandchild leaf inside it.
    let outer = crate::ui::UiScope::new(&mut app.world, root).spawn(
        Disclosure::build("Outer")
            .open(true)
            .on_event(Disclosure::Toggled, on_disclosure_toggled::callback()),
    );
    let inner = crate::ui::UiScope::new(&mut app.world, outer)
        .spawn(Disclosure::build("Inner").open(false));
    let leaf = crate::ui::UiScope::new(&mut app.world, inner)
        .spawn(crate::ui::widgets::Text::new("Nested Leaf"));
    app.render().unwrap();

    assert!(!app.world.has::<Hidden>(inner));
    assert!(app.world.has::<Hidden>(leaf));

    // Cursor is Pointer on header row, None below header.
    let outer_rect = app.world.get::<ComputedRect>(outer).unwrap().0;
    assert_eq!(
        resolve_disclosure_cursor(
            &app.world,
            outer,
            true,
            true,
            Some((
                outer_rect.x + Fixed::from_int(10),
                outer_rect.y + Fixed::from_int(10)
            ))
        ),
        Some(CursorIcon::Pointer)
    );
    assert_eq!(
        resolve_disclosure_cursor(
            &app.world,
            outer,
            true,
            true,
            Some((
                outer_rect.x + Fixed::from_int(10),
                outer_rect.y + Fixed::from_int(40)
            ))
        ),
        None
    );

    // Click outer header -> collapses outer (inner becomes Hidden).
    let tap_x = outer_rect.x + Fixed::from_int(20);
    let tap_y = outer_rect.y + Fixed::from_int(10);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: tap_x,
        y: tap_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: tap_x,
        y: tap_y,
    });
    app.render().unwrap();
    assert!(!app.world.get::<Disclosure>(outer).unwrap().open);
    assert!(app.world.has::<Hidden>(inner));
    assert!(app.world.has::<Hidden>(leaf));

    // Re-open outer -> inner becomes visible again, BUT leaf stays Hidden because inner is still closed!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: tap_x,
        y: tap_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: tap_x,
        y: tap_y,
    });
    app.render().unwrap();
    assert!(app.world.get::<Disclosure>(outer).unwrap().open);
    assert!(!app.world.has::<Hidden>(inner));
    assert!(app.world.has::<Hidden>(leaf));

    // Click inner header -> opens inner & reveals leaf WITHOUT collapsing outer!
    let inner_rect = app.world.get::<ComputedRect>(inner).unwrap().0;
    let ix = inner_rect.x + Fixed::from_int(20);
    let iy = inner_rect.y + Fixed::from_int(10);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: ix,
        y: iy,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: ix,
        y: iy,
    });
    app.render().unwrap();

    assert!(app.world.get::<Disclosure>(outer).unwrap().open);
    assert!(app.world.get::<Disclosure>(inner).unwrap().open);
    assert!(!app.world.has::<Hidden>(leaf));
    assert_eq!(
        app.world.resource::<DisclosureLog>().unwrap().states,
        alloc::vec![false, true]
    );
}

#[test]
fn disclosure_reactive_ui_dsl_updates_open_and_title() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let open = Signal::new(false);
    let title = Signal::new("Details");
    let mut app = App::headless(240, 160);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |cx| {
        let open_sig = open.clone();
        let title_sig = title.clone();
        ui! {
            Disclosure (title: ${ title_sig.get() }, open: ${ open_sig.get() }) {
                View (height: 24)
            }
        }
    });
    app.render().unwrap();
    let child = app.world.get::<crate::ui::Children>(entity).unwrap().0[0];
    assert_eq!(
        app.world.get::<Disclosure>(entity).unwrap().title,
        "Details"
    );
    assert!(!app.world.get::<Disclosure>(entity).unwrap().open);
    assert!(app.world.has::<Hidden>(child));

    open.set(true);
    title.set("Expanded");
    app.render().unwrap();
    assert_eq!(
        app.world.get::<Disclosure>(entity).unwrap().title,
        "Expanded"
    );
    assert!(app.world.get::<Disclosure>(entity).unwrap().open);
    assert!(!app.world.has::<Hidden>(child));
}
