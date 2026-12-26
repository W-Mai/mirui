use super::view::{CornerReticle, corner_reticle_render, diamond_render};
use super::*;
use crate::input::event::gesture::GestureEvent;
use crate::prelude::*;
use crate::surface::framebuf::FramebufSurface;
use crate::ui::{Children, ComputedRect, PaintPhase, Style};

#[test]
fn diamond_view_keeps_its_dispatch_contract() {
    let view = diamond_render::view();
    assert_eq!(view.name(), "Diamond");
    assert_eq!(view.priority(), Some(60));
    assert_eq!(
        view.component_filter(),
        Some(crate::ecs::ComponentKey::of::<Diamond>())
    );

    let reticle = corner_reticle_render::view();
    assert_eq!(reticle.name(), "CornerReticle");
    assert_eq!(reticle.priority(), Some(80));
    assert_eq!(reticle.paint_phase(), Some(PaintPhase::AfterChildren));
    assert_eq!(
        reticle.component_filter(),
        Some(crate::ecs::ComponentKey::of::<CornerReticle>())
    );
}

#[test]
fn build_widgets_smoke() {
    let mut app = App::builder(FramebufSurface::headless(320, 220)).build();
    let parent = app.spawn_root().id();
    setup_app(&mut app, parent);
    app.set_root(parent);
    app.try_step().unwrap();
    assert!(
        app.world
            .get::<Children>(parent)
            .is_some_and(|c| !c.0.is_empty()),
    );
    let tile0 = app.world.find_by_id("custom_view_tile_0").unwrap();
    assert!(app.world.get::<CornerReticle>(tile0).is_some());
}

#[test]
fn diamond_geometry_stays_in_static_storage() {
    assert!(super::view::DIAMOND_PATH.is_borrowed());
}

#[test]
fn tap_cycles_diamond_color() {
    let mut app = App::builder(FramebufSurface::headless(320, 220)).build();
    let parent = app.spawn_root().id();
    setup_app(&mut app, parent);
    let world = &mut app.world;
    let row = world.find_by_id("custom_view_tiles").unwrap();
    let d0 = world.get::<Children>(row).unwrap().0[0];

    assert_eq!(world.get::<Diamond>(d0).map(|d| d.color), Some(PALETTE[0]));
    {
        let decision = crate::__macro_support::dispatch_entity_gesture(
            world,
            &GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target: d0,
            },
            0,
        )
        .unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
        assert_eq!(decision, crate::input::event::BubbleControl::Prevent);
    };
    assert_eq!(world.get::<Diamond>(d0).map(|d| d.color), Some(PALETTE[1]));
}

#[test]
fn ring_toggle_switches_between_layout_invariant_outline_and_insetting_border() {
    let mut app = App::builder(FramebufSurface::headless(320, 220)).build();
    let parent = app.spawn_root().id();
    setup_app(&mut app, parent);
    app.set_root(parent);
    app.try_step().unwrap();

    let tile0 = app.world.find_by_id("custom_view_tile_0").unwrap();
    let inner0 = app.world.find_by_id("custom_view_inner_0").unwrap();
    let toggle = app.world.find_by_id("custom_view_ring_toggle").unwrap();

    assert_eq!(
        app.world.get::<Outline>(tile0).unwrap().width,
        Fixed::from_int(4)
    );
    assert_eq!(
        app.world.get::<Style>(tile0).unwrap().border_width,
        Fixed::ZERO
    );
    let inner_with_outline = app.world.get::<ComputedRect>(inner0).unwrap().0;

    // Tap the ring toggle button -> switches from Outline to 4px Border (insets inner box by 8px).
    let _ = crate::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: toggle,
        },
        0,
    )
    .unwrap();
    crate::__macro_support::flush_entity_events(&mut app.world).unwrap();
    app.try_step().unwrap();

    assert_eq!(app.world.get::<Outline>(tile0).unwrap().width, Fixed::ZERO);
    assert_eq!(
        app.world.get::<Style>(tile0).unwrap().border_width,
        Fixed::from_int(4)
    );
    let inner_with_border = app.world.get::<ComputedRect>(inner0).unwrap().0;
    assert_eq!(
        inner_with_outline.w - inner_with_border.w,
        Fixed::from_int(8),
        "4px border should inset inner child width by 8px compared to 0px-shift Outline"
    );
    assert_eq!(
        inner_with_outline.h - inner_with_border.h,
        Fixed::from_int(8),
        "4px border should inset inner child height by 8px compared to 0px-shift Outline"
    );
}
