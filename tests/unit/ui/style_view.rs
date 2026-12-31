use super::*;
use crate::ecs::World;
use crate::render::renderer::{RenderError, Renderer};
use crate::test_support::tracked_allocations;
use crate::types::{Color, Rect, Transform};
use crate::ui::theme::WidgetState;
use crate::ui::view::{PaintCtx, ViewInvalidation};
use crate::ui::{ColorToken, Theme};

#[test]
fn border_radius_visual_write_updates_border_coverage() {
    use crate::ui::property::{PropertyChange, apply_to_world, prop};
    use crate::ui::theme::ThemedColor;

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(
        entity,
        Style {
            border_color: Some(ThemedColor::Raw(Color::rgb(255, 255, 255))),
            border_width: Fixed::from_int(2),
            ..Style::default()
        },
    );
    let rect = Rect::new(0, 0, 40, 40);
    let measure = |world: &World| {
        style_measurement(world, entity, rect, Fixed::ONE, &|_| None)
            .unwrap()
            .coverage
    };
    let square = measure(&world);
    assert_eq!(
        apply_to_world::<prop::BorderRadius>(&mut world, entity, Fixed::from_int(6)),
        PropertyChange::Visual,
    );
    assert_ne!(square, measure(&world));
}

#[derive(Default)]
struct Trace {
    colors: [Option<Color>; 2],
    draws: usize,
    failure: Option<RenderError>,
}

impl Renderer for Trace {
    type TargetState = ();

    fn route(
        &self,
        _: &crate::render::DrawRequest<'_, '_>,
    ) -> Result<crate::render::RenderRoute, RenderError> {
        Ok(crate::render::RenderRoute::Native)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        match *request.command {
            DrawCommand::Fill { color, .. } => self.colors[0] = Some(color),
            DrawCommand::Border { color, .. } => self.colors[1] = Some(color),
            _ => panic!("unexpected Style request"),
        }
        self.draws += 1;
        self.failure.map_or(Ok(()), Err)
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

#[test]
fn typed_style_descriptor_preserves_layout_invalidation_without_allocating() {
    for _ in 0..2 {
        let mut descriptor = None;
        assert_eq!(tracked_allocations(|| descriptor = Some(view())), 0);
        let descriptor = descriptor.unwrap();
        assert_eq!(descriptor.name(), "Style");
        assert_eq!(
            descriptor.component_filter(),
            Some(crate::ecs::ComponentKey::of::<Style>())
        );
        assert_eq!(descriptor.priority(), Some(50));
        assert_eq!(descriptor.invalidation(), ViewInvalidation::Layout);
        assert!(descriptor.render().is_some());
        assert!(descriptor.auto_attach().is_none());
        assert!(descriptor.inputs().is_none());
        assert!(descriptor.observation().is_none());
        let mut installed = 0;
        assert_eq!(
            tracked_allocations(|| {
                descriptor.install(|_| installed += 1);
            }),
            0
        );
        assert_eq!(installed, 0);
    }
}

#[test]
fn required_theme_is_refetched_and_background_and_failure_state_are_shared() {
    let mut world = World::new();
    let node = world.spawn_empty();
    let style = Style {
        bg_color: Some(ColorToken::Primary.into()),
        border_color: Some(ColorToken::Outline.into()),
        border_width: Fixed::ONE,
        border_radius: Fixed::from_int(4),
        ..Style::default()
    };
    world.insert(node, style.clone());
    let render = view().render().unwrap();
    let rect = Rect::new(7, 11, 40, 20);

    for theme in [Theme::dark(), Theme::light()] {
        world.insert_resource(theme);
        for state in [
            WidgetState::Enabled,
            WidgetState::Hovered,
            WidgetState::Disabled,
        ] {
            let theme = world.resource::<Theme>().unwrap();
            let expected = [
                Some(theme.resolve_in(ColorToken::Primary, state)),
                Some(theme.resolve_in(ColorToken::Outline, state)),
            ];
            for _ in 0..2 {
                let mut trace = Trace::default();
                {
                    let mut paint = PaintCtx::new(
                        &mut trace,
                        &style,
                        &rect,
                        &rect,
                        Transform::IDENTITY,
                        None,
                        state,
                    );
                    assert_eq!(tracked_allocations(|| render(&world, node, &mut paint)), 0);
                    assert!(paint.background_handled());
                    assert_eq!(paint.error(), None);
                    assert_eq!(tracked_allocations(|| render(&world, node, &mut paint)), 0);
                }
                assert_eq!(trace.colors, expected);
                assert_eq!(trace.draws, 3);
            }
        }
    }

    let mut trace = Trace {
        failure: Some(RenderError::BackendFailure),
        ..Trace::default()
    };
    {
        let mut paint = PaintCtx::new(
            &mut trace,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        assert_eq!(tracked_allocations(|| render(&world, node, &mut paint)), 0);
        assert_eq!(paint.error(), Some(RenderError::BackendFailure));
        assert!(paint.background_handled());
        assert_eq!(tracked_allocations(|| render(&world, node, &mut paint)), 0);
    }
    assert_eq!(trace.draws, 1);

    world.remove_resource::<Theme>();
    let mut trace = Trace::default();
    {
        let mut paint = PaintCtx::new(
            &mut trace,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            render(&world, node, &mut paint);
        }));
        assert!(error.is_err());
        assert!(!paint.background_handled());
    }
    assert_eq!(trace.draws, 0);
}

#[test]
fn transparent_focusable_and_outlined_controls_report_inward_frame_coverage() {
    use crate::input::event::focus::{FocusState, Focusable};
    use crate::ui::Outline;
    use crate::ui::dirty::PaintCoverage;

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(
        entity,
        Style {
            border_radius: Fixed::from_int(4),
            ..Style::default()
        },
    );
    let rect = Rect::new(10, 10, 40, 20);

    // Transparent, unfocused, no outline -> empty coverage.
    assert_eq!(
        style_measurement(&world, entity, rect, Fixed::ONE, &|_| None)
            .unwrap()
            .coverage,
        PaintCoverage::EMPTY
    );

    // Transparent with Outline(width = 2, radius = 4) -> inward frame inset by max(2, 4) = 4.
    world.insert(entity, Outline::new(ColorToken::Primary, 2));
    assert_eq!(
        style_measurement(&world, entity, rect, Fixed::ONE, &|_| None)
            .unwrap()
            .coverage,
        PaintCoverage::frame(rect, rect.inset_uniform(Fixed::from_int(4)))
    );

    // Remove Outline, focus transparent Focusable -> frame inset by max(1, 4) = 4 (never culled).
    world.remove::<Outline>(entity);
    world.insert(entity, Focusable);
    world.insert_resource(FocusState {
        focused: Some(entity),
        ..FocusState::default()
    });
    assert_eq!(
        style_measurement(&world, entity, rect, Fixed::ONE, &|_| None)
            .unwrap()
            .coverage,
        PaintCoverage::frame(rect, rect.inset_uniform(Fixed::from_int(4)))
    );
}

#[test]
fn suppress_focus_ring_hides_framework_ring_while_preserving_outline_and_focus() {
    use crate::input::event::focus::{FocusState, Focusable};
    use crate::ui::Outline;
    use crate::ui::dirty::PaintCoverage;

    let mut world = World::new();
    let entity = world.spawn_empty();
    let style = Style {
        border_radius: Fixed::from_int(4),
        ..Style::default()
    };
    world.insert(entity, style.clone());
    world.insert(entity, Focusable);
    world.insert_resource(FocusState {
        focused: Some(entity),
        ..FocusState::default()
    });
    let theme = Theme::dark();
    let rect = Rect::new(10, 10, 40, 20);

    // Focused Focusable draws the framework focus ring by default.
    let default_overlay =
        resolve_entity_overlay(&world, entity, &style, &theme, WidgetState::Enabled)
            .expect("focused Focusable draws default focus ring");
    assert_eq!(
        default_overlay.color,
        theme.resolve_in(ColorToken::Focus, WidgetState::Enabled)
    );
    assert_eq!(entity_overlay_width(&world, entity, &style), Fixed::ONE);

    // Attaching SuppressFocusRing hides the automatic focus ring and empties transparent coverage
    // while leaving FocusState intact.
    world.insert(entity, SuppressFocusRing::new());
    assert_eq!(
        resolve_entity_overlay(&world, entity, &style, &theme, WidgetState::Enabled),
        None
    );
    assert_eq!(entity_overlay_width(&world, entity, &style), Fixed::ZERO);
    assert_eq!(
        style_measurement(&world, entity, rect, Fixed::ONE, &|_| None)
            .unwrap()
            .coverage,
        PaintCoverage::EMPTY
    );
    assert_eq!(
        world.resource::<FocusState>().unwrap().focused,
        Some(entity)
    );

    // Explicit Outline still renders even when SuppressFocusRing is present.
    world.insert(entity, Outline::new(ColorToken::Primary, 2));
    let outline_overlay =
        resolve_entity_overlay(&world, entity, &style, &theme, WidgetState::Enabled)
            .expect("explicit Outline remains visible with SuppressFocusRing");
    assert_eq!(
        outline_overlay.color,
        theme.resolve_in(ColorToken::Primary, WidgetState::Enabled)
    );
    assert_eq!(outline_overlay.width, Fixed::from_int(2));
    assert_eq!(
        entity_overlay_width(&world, entity, &style),
        Fixed::from_int(2)
    );
}
