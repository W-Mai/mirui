use super::*;
use crate::render::renderer::{RenderError, RenderFeature, Renderer};
use crate::render::texture::ColorFormat;
use crate::surface::DisplayInfo;
use crate::types::{Dimension, Transform};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::{Children, HitTarget, Parent, Style, WidgetRoot};

fn make_world() -> World {
    crate::app::App::headless(128, 128).world
}

#[test]
fn cursor_draw_failure_reaches_paint_context() {
    struct RejectRenderer;
    impl Renderer for RejectRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            Err(RenderError::Unsupported(RenderFeature::AffineGeometry))
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, OverlayCursor);
    let mut feedback = InputFeedback::enabled();
    feedback.cursor.current.present = true;
    feedback.cursor.mode = CursorFeedbackMode::MagneticRect;
    feedback.cursor.current.target_rect = Some(Rect::new(0, 0, 16, 16));
    world.insert_resource(feedback);
    let style = Style::default();
    let rect = Rect::new(0, 0, 16, 16);
    let mut renderer = RejectRenderer;
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        crate::ui::theme::WidgetState::Enabled,
    );
    view().render().unwrap()(&world, entity, &mut paint);
    assert_eq!(
        paint.error(),
        Some(RenderError::Unsupported(RenderFeature::AffineGeometry))
    );
    world
        .resource_mut::<InputFeedback>()
        .unwrap()
        .cursor
        .current
        .present = false;
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        crate::ui::theme::WidgetState::Enabled,
    );
    view().render().unwrap()(&world, entity, &mut paint);
    assert_eq!(paint.error(), None);
    assert!(paint.background_handled());
}

fn spawn_widget(world: &mut World, parent: Option<Entity>, style: Style) -> Entity {
    let e = world.spawn_empty();
    world.insert(e, Widget::default());
    world.insert(e, style);
    if let Some(p) = parent {
        world.insert(e, Parent(p));
        if let Some(children) = world.get_mut::<Children>(p) {
            children.0.push(e);
        } else {
            world.insert(p, Children(alloc::vec![e]));
        }
    }
    e
}

fn root_with_target(world: &mut World) -> Entity {
    world.insert_resource(DisplayInfo {
        width: 128,
        height: 128,
        scale: Fixed::ONE,
        format: ColorFormat::RGBA8888,
    });
    world.insert_resource(InputFeedback::enabled());
    let root = spawn_widget(
        world,
        None,
        Style {
            layout: LayoutStyle {
                width: Dimension::px(128),
                height: Dimension::px(128),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let target = spawn_widget(
        world,
        Some(root),
        Style {
            layout: LayoutStyle {
                width: Dimension::px(64),
                height: Dimension::px(64),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(target, HitTarget);
    world.insert_resource(WidgetRoot(root));
    crate::ui::render_system::try_update_layout(
        world,
        root,
        &crate::types::Viewport::new(128, 128, Fixed::ONE),
    )
    .unwrap();
    root
}

#[test]
fn cursor_system_lazy_spawns_overlay_on_first_pointer() {
    let mut world = make_world();
    root_with_target(&mut world);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
        down: false,
        event_seq: 1,
    });

    assert!(
        world
            .resource::<InputFeedback>()
            .unwrap()
            .cursor
            .entity
            .is_none(),
        "no entity before pointer"
    );
    cursor_feedback_system(&mut world).unwrap();
    assert!(
        world
            .resource::<InputFeedback>()
            .unwrap()
            .cursor
            .entity
            .is_some(),
        "system should spawn overlay entity",
    );
}

#[test]
fn cursor_system_marks_dirty_on_change() {
    let mut world = make_world();
    root_with_target(&mut world);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
        down: false,
        event_seq: 1,
    });
    cursor_feedback_system(&mut world).unwrap();
    let entity = world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .entity
        .expect("spawned");
    // Walker normally consumes Dirty; assert it was set this frame.
    assert!(world.get::<Dirty>(entity).is_some());

    world.remove::<Dirty>(entity);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(20),
        y: Fixed::from_int(20),
        down: false,
        event_seq: 2,
    });
    cursor_feedback_system(&mut world).unwrap();
    assert!(
        world.get::<Dirty>(entity).is_some(),
        "move should re-mark dirty"
    );
}

#[test]
fn absent_cursor_does_not_spawn_and_leaving_invalidates_existing_overlay() {
    let mut world = make_world();
    root_with_target(&mut world);
    world.insert_resource(PointerCursor::default());
    cursor_feedback_system(&mut world).unwrap();
    assert!(
        world
            .resource::<InputFeedback>()
            .unwrap()
            .cursor
            .entity
            .is_none()
    );
    let cursor = world.resource_mut::<PointerCursor>().unwrap();
    cursor.present = true;
    cursor.x = 12.into();
    cursor.y = 14.into();
    cursor_feedback_system(&mut world).unwrap();
    let entity = world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .entity
        .unwrap();
    world.remove::<Dirty>(entity);
    world.resource_mut::<PointerCursor>().unwrap().present = false;
    cursor_feedback_system(&mut world).unwrap();
    let feedback = world.resource::<InputFeedback>().unwrap();
    assert!(!feedback.cursor.current.present);
    assert!(feedback.cursor.current.target.is_none());
    assert!(world.get::<Dirty>(entity).is_some());
    world.remove::<Dirty>(entity);
    cursor_feedback_system(&mut world).unwrap();
    assert!(world.get::<Dirty>(entity).is_none());
}

#[test]
fn cursor_system_recomputes_when_layout_shifts_under_static_pointer() {
    let mut world = make_world();
    let root = root_with_target(&mut world);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(40),
        y: Fixed::from_int(40),
        down: false,
        event_seq: 1,
    });
    // Configure MagneticRect mode so the overlay tracks target_rect.
    let mut fb = world.resource::<InputFeedback>().copied().unwrap();
    fb.cursor.mode = CursorFeedbackMode::MagneticRect;
    world.insert_resource(fb);
    cursor_feedback_system(&mut world).unwrap();
    let entity = world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .entity
        .expect("spawned");
    let cached_target = world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .current
        .target_rect;
    assert!(
        cached_target.is_some(),
        "magnetic rect should latch onto target"
    );
    world.remove::<Dirty>(entity);

    // Move the target entity under a static pointer (simulates a
    // scroll-blit shifting children below). Without the layout-
    // motion gate, the short-circuit returns on stale (x, y, down)
    // and leaves the magnetic overlay frozen on the old position.
    let target = world
        .get::<Children>(root)
        .map(|c| c.0[0])
        .expect("child target");
    let prev_rect = world.get::<ComputedRect>(target).map(|r| r.0).unwrap();
    let style = world.get_mut::<Style>(target).expect("target style");
    style.layout.position = Position::Absolute;
    style.layout.left = Dimension::px(0);
    style.layout.top = Dimension::px(20);
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &crate::types::Viewport::new(128, 128, Fixed::ONE),
    )
    .unwrap();

    // Layout-motion signal that triggers the gate: a published
    // shift on the previous frame.
    use crate::ui::dirty::{DirtyRegions, RegionShift};
    let mut plan = DirtyRegions::new();
    plan.shifts.push(RegionShift {
        area: crate::types::Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(128),
            Fixed::from_int(128),
        ),
        dx: Fixed::ZERO,
        dy: Fixed::from_int(-4),
    });
    world.insert_resource(crate::ui::render_system::LastDirtyRegions(plan));
    cursor_feedback_system(&mut world).unwrap();
    let new_target = world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .current
        .target_rect;
    assert_eq!(
        new_target.map(|r| r.y),
        Some(prev_rect.y + Fixed::from_int(20)),
        "magnetic rect must follow shifted target, not stay on cached y",
    );
    assert!(
        world.get::<Dirty>(entity).is_some(),
        "overlay must Dirty so its position updates this frame",
    );
}

#[test]
fn cursor_system_skips_when_visual_unchanged() {
    let mut world = make_world();
    root_with_target(&mut world);
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
        down: false,
        event_seq: 1,
    });
    cursor_feedback_system(&mut world).unwrap();
    let entity = world
        .resource::<InputFeedback>()
        .unwrap()
        .cursor
        .entity
        .expect("spawned");
    world.remove::<Dirty>(entity);

    // Same event_seq + same visual → no work.
    cursor_feedback_system(&mut world).unwrap();
    assert!(world.get::<Dirty>(entity).is_none());
}
