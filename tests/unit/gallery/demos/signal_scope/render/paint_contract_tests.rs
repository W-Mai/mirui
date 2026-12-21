use super::*;
use crate::render::canvas::Paint;
use crate::render::command::DrawCommand;
use crate::render::renderer::{DrawRequest, RenderError, Renderer};
use crate::test_support::tracked_allocations;
use crate::ui::{Style, theme::WidgetState};

struct Trace {
    paths: [*const crate::render::path::PathCmd; 2],
    calls: usize,
    fail: bool,
}

impl Renderer for Trace {
    type TargetState = ();

    fn route(&self, _: &DrawRequest<'_, '_>) -> Result<crate::render::RenderRoute, RenderError> {
        Ok(crate::render::RenderRoute::Native)
    }

    fn submit(&mut self, draw: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = draw.request();
        self.calls += 1;
        if self.fail {
            return Err(RenderError::BackendFailure);
        }
        if let DrawCommand::StrokePath {
            path,
            paint: Paint::Color(color),
            ..
        } = request.command
        {
            let color = Color::from(*color);
            if let Some(channel) = [CHANNEL_A, CHANNEL_B]
                .iter()
                .position(|value| *value == color)
            {
                assert_eq!(path.commands().as_ptr(), self.paths[channel]);
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

#[test]
fn scope_canvas_paint_refetches_scratch_and_reuses_wave_storage_without_allocating() {
    let mut app = App::headless(1, 1);
    let model = app.add_model(ScopeModel::default()).finish();
    let node = app.world.spawn_empty();
    app.world.insert(node, ScopeCanvas { model });
    let view = scope_view();
    assert_eq!(view.name(), "ScopeCanvas");
    assert_eq!(view.priority(), Some(61));
    assert_eq!(
        view.component_filter(),
        Some(crate::ecs::ComponentKey::of::<ScopeCanvas>())
    );
    assert_eq!(
        view.invalidation(),
        crate::ui::view::ViewInvalidation::Visual
    );
    let render = view.render().unwrap();
    let style = Style::default();
    let rect = Rect::new(11, 17, 640, 360);
    let transform = Transform {
        m00: Fixed::from_ratio(5, 4),
        m11: Fixed::from_ratio(3, 4),
        tx: Fixed::from_int(7),
        ty: Fixed::from_int(13),
        ..Transform::IDENTITY
    };
    for _ in 0..2 {
        app.world.insert_resource(ScopeWaveScratch::default());
        let scratch = app.world.resource::<ScopeWaveScratch>().unwrap();
        let paths = {
            let paths = scratch.paths.borrow();
            [paths[0].commands().as_ptr(), paths[1].commands().as_ptr()]
        };
        for fail in [false, true] {
            for _ in 0..2 {
                let mut renderer = Trace {
                    paths,
                    calls: 0,
                    fail,
                };
                let mut paint = PaintCtx::new(
                    &mut renderer,
                    &style,
                    &rect,
                    &rect,
                    transform,
                    None,
                    WidgetState::Enabled,
                );
                assert_eq!(
                    tracked_allocations(|| render(&app.world, node, &mut paint)),
                    0
                );
                assert_eq!(
                    paint.error(),
                    if fail {
                        Some(RenderError::BackendFailure)
                    } else {
                        None
                    }
                );
                if !fail {
                    assert!(renderer.calls > 0);
                } else {
                    assert_eq!(renderer.calls, 1);
                }
            }
        }
    }
}
