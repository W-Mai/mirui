use super::*;
use crate::input::event::focus::Focusable;
use crate::input::event::gesture::Tap;
use crate::input::event::scroll::ScrollConfig;
use crate::surface::{MaximizeRequest, WindowControlHost, WindowState};
use crate::types::Fixed;
use crate::ui::{Parent, UserState};

#[crate::event]
fn noop_tap(_event: event!(Tap)) {}

#[test]
fn drag_region_handles_empty_space_and_double_click_maximize() {
    let mut world = World::new();
    let host = WindowControlHost::new(WindowState::default());
    world.insert_resource(host.control());

    let titlebar = world.spawn(WindowDragRegion::new());
    let title_text = world.spawn(Parent(titlebar));

    // Clicking a plain non-interactive label child inside the titlebar drags the window.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(120),
        Fixed::from_int(18),
        100
    ));
    assert!(host.take_drag());
    assert_eq!(host.take_maximize(), None);

    // Second click within 400 ms and 6 lpx toggles maximize instead of dragging.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(123),
        Fixed::from_int(20),
        350
    ));
    assert!(!host.take_drag());
    assert_eq!(host.take_maximize(), Some(MaximizeRequest::Toggle));

    // Third click starts a fresh drag because the double-click reset the tracker.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(123),
        Fixed::from_int(20),
        500
    ));
    assert!(host.take_drag());
    assert_eq!(host.take_maximize(), None);

    // Click far away (> 6 lpx) starts a fresh drag rather than double-click maximize.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(160),
        Fixed::from_int(20),
        600
    ));
    assert!(host.take_drag());
    assert_eq!(host.take_maximize(), None);
}

#[test]
fn interactive_descendants_and_disabled_regions_suppress_window_drag() {
    let mut world = World::new();
    crate::input::event::runtime::initialize(&mut world);
    let host = WindowControlHost::new(WindowState::default());
    world.insert_resource(host.control());

    let titlebar = world.spawn(WindowDragRegion::new());
    let focusable_btn = world.spawn((Focusable, Parent(titlebar)));
    let btn_icon = world.spawn(Parent(focusable_btn));
    let scroll_strip = world.spawn((ScrollConfig::default(), Parent(titlebar)));
    let custom_clickable = world.spawn(Parent(titlebar));
    crate::input::event::runtime::install_entity(
        &mut world,
        custom_clickable,
        crate::input::event::contract::EventKey::<Tap>::new(),
        noop_tap::callback::<crate::input::event::callback::NodeContext>(),
    )
    .unwrap();

    assert_eq!(resolve_drag_region(&world, focusable_btn), None);
    assert_eq!(resolve_drag_region(&world, btn_icon), None);
    assert_eq!(resolve_drag_region(&world, scroll_strip), None);
    assert_eq!(resolve_drag_region(&world, custom_clickable), None);
    assert!(!try_handle_window_drag(
        &mut world,
        btn_icon,
        Fixed::from_int(20),
        Fixed::from_int(18),
        10
    ));
    assert!(!host.has_pending());

    // Disabled drag region must not initiate window dragging.
    world.insert(titlebar, UserState::Disabled);
    assert_eq!(resolve_drag_region(&world, titlebar), None);
}
