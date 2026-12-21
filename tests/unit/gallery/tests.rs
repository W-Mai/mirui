use super::*;
use crate::types::{Fixed, Rect};

#[test]
fn demo_sizes_retain_optional_bounds_and_derive_fixed_canvases() {
    assert_eq!(
        DemoSize::constraints(Some(120), None, Some(640), Some(480)),
        DemoSize {
            min_width: Some(120),
            min_height: None,
            max_width: Some(640),
            max_height: Some(480),
        }
    );
    assert_eq!(DemoSize::fixed(480, 320).fixed_size(), Some((480, 320)));
    assert_eq!(DemoSize::at_most(480, 320).fixed_size(), None);
    assert_eq!(DemoSize::range(320, 240, 1024, 720).fixed_size(), None);
}

#[test]
#[should_panic(expected = "a demo size needs at least one bound")]
fn demo_size_rejects_an_unbounded_contract() {
    let _ = DemoSize::constraints(None, None, None, None);
}

#[test]
#[should_panic(expected = "minimum width exceeds maximum width")]
fn demo_size_rejects_an_inverted_width_range() {
    let _ = DemoSize::constraints(Some(481), None, Some(480), None);
}

#[test]
#[should_panic(expected = "maximum height must be positive")]
fn demo_size_rejects_zero_bounds() {
    let _ = DemoSize::constraints(None, None, None, Some(0));
}

#[test]
fn logical_canvas_is_centered_and_contained() {
    let rect = Rect::new(10, 20, 300, 500);
    let transform = fit_logical_canvas(rect, crate::types::Transform::IDENTITY, 400, 200);
    let top_left = transform.apply_point(crate::types::Point::ZERO);
    let bottom_right = transform.apply_point(crate::types::Point::new(400, 200));
    assert_eq!(top_left.x, rect.x);
    assert_eq!(top_left.y, Fixed::from_int(195));
    assert_eq!(bottom_right.x, rect.x + rect.w);
    assert_eq!(bottom_right.y, Fixed::from_int(345));
}

#[test]
fn prepared_surface_never_grows_during_render() {
    let mut scratch = SceneReplayWorkspace::new(16);
    let rect = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::from_int(3),
        h: Fixed::from_int(2),
    };

    let required = SceneReplayWorkspace::required_bytes(rect, Fixed::from_int(2)).unwrap();
    scratch.prepare(required);
    scratch
        .with_prepared_surface(rect, Fixed::from_int(2), |rgba| {
            assert_eq!(rgba.len(), 6 * 4 * 4);
        })
        .unwrap();
    assert_eq!(scratch.0.get_mut().len(), required);

    let larger = Rect {
        w: Fixed::from_int(4),
        ..rect
    };
    assert_eq!(
        scratch.with_prepared_surface(larger, Fixed::from_int(2), |_| ()),
        Err(SceneWorkspaceError::InsufficientCapacity {
            required: 8 * 4 * 4,
            prepared: required,
        })
    );
    assert_eq!(scratch.0.get_mut().len(), required);
}

#[test]
fn viewport_preparation_tracks_physical_resize() {
    let mut scratch = SceneReplayWorkspace::new(0);
    scratch
        .prepare_viewport(crate::types::Viewport::new(320, 180, Fixed::from_int(2)))
        .unwrap();
    assert_eq!(scratch.0.get_mut().len(), 320 * 180 * 4);

    scratch
        .prepare_viewport(crate::types::Viewport::new(640, 360, Fixed::ONE))
        .unwrap();
    assert_eq!(scratch.0.get_mut().len(), 640 * 360 * 4);
}

#[test]
fn typed_scene_views_reuse_workspace_and_preserve_replay_requests() {
    use crate::ecs::{Component, World};
    use crate::render::command::DrawCommand;
    use crate::render::renderer::{DrawRequest, RenderError, RenderRoute, Renderer};
    use crate::types::Transform;
    use crate::ui::Style;
    use crate::ui::theme::WidgetState;
    use crate::ui::view::{PaintCtx, View, ViewInvalidation};

    struct RejectingRenderer {
        transform: Transform,
        area: Rect,
        clip: Rect,
        calls: core::cell::Cell<usize>,
    }
    impl Renderer for RejectingRenderer {
        type TargetState = ();

        fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
            let DrawCommand::Fill {
                area, transform, ..
            } = request.command
            else {
                panic!("the scene starts with its logical canvas background");
            };
            assert_eq!(*area, self.area);
            assert_eq!(*transform, self.transform);
            assert_eq!(request.clip, self.clip);
            self.calls.set(self.calls.get() + 1);
            Err(RenderError::BackendFailure)
        }

        fn submit(&mut self, _: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            panic!("failed preflight must not submit draws");
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    fn check<T: Component>(component: T, view: View, name: &'static str, width: i32, height: i32) {
        assert_eq!(view.name(), name);
        assert_eq!(
            view.component_filter(),
            Some(crate::ecs::ComponentKey::of::<T>())
        );
        assert_eq!(view.priority(), Some(60));
        assert_eq!(view.invalidation(), ViewInvalidation::Visual);
        assert!(view.auto_attach().is_none());
        assert!(view.inputs().is_none());

        let mut world = World::new();
        let node = world.spawn_empty();
        world.insert(node, component);
        let rect = Rect::new(4, 8, 40, 48);
        let bytes = SceneReplayWorkspace::required_bytes(rect, Fixed::ONE).unwrap();
        world.insert_resource(SceneReplayWorkspace::new(bytes));
        let storage = world
            .resource::<SceneReplayWorkspace>()
            .unwrap()
            .0
            .borrow()
            .as_ptr();
        let style = Style::default();
        let render = view.render().unwrap();

        for _ in 0..2 {
            let parent = Transform::translate(Fixed::from_int(2), Fixed::from_int(3));
            let mut renderer = RejectingRenderer {
                transform: fit_logical_canvas(rect, parent, width, height),
                area: Rect::new(0, 0, width, height),
                clip: rect,
                calls: core::cell::Cell::new(0),
            };
            let mut paint = PaintCtx::new(
                &mut renderer,
                &style,
                &rect,
                &rect,
                parent,
                None,
                WidgetState::Enabled,
            );
            assert_eq!(
                crate::test_support::tracked_allocations(|| render(&world, node, &mut paint)),
                0,
            );
            assert_eq!(paint.error(), Some(RenderError::BackendFailure));
            assert_eq!(renderer.calls.get(), 1);
            let workspace = world.resource::<SceneReplayWorkspace>().unwrap().0.borrow();
            assert_eq!(workspace.as_ptr(), storage);
            assert_eq!(workspace.len(), bytes);
        }
    }

    check(
        demos::render_showcase::RenderShowcase,
        demos::render_showcase::showcase_view(),
        "RenderShowcase",
        640,
        660,
    );
    check(
        demos::blur_filter::BlurFilter,
        demos::blur_filter::blur_filter_view(),
        "BlurFilter",
        480,
        240,
    );
}
