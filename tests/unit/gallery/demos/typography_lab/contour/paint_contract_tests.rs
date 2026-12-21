use super::*;
use crate::render::font::{Font, default_font_manager};
use crate::render::renderer::{DrawRequest, RenderError, Renderer};
use crate::test_support::tracked_allocations;
use crate::ui::view::PaintCtx;
use crate::ui::{Style, theme::WidgetState};

struct Trace {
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
        assert!(matches!(request.command, DrawCommand::Fill { .. }));
        self.calls += 1;
        if self.fail {
            Err(RenderError::BackendFailure)
        } else {
            Ok(())
        }
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
}

fn prepared_manager(with_custom_font: bool) -> FontManager {
    let manager = default_font_manager();
    if with_custom_font {
        let font = Font::from_mirx_with(
            "contour",
            24,
            super::super::UI_FONT,
            &mirx::reader::PayloadLimits::HOST,
        )
        .unwrap();
        manager.add_static(UI, font);
    }
    manager.prefetch(UI.cache_key());
    manager
}

#[test]
fn contour_view_refetches_resources_without_allocating_parameter_storage() {
    let mut app = App::headless(1, 1);
    let node = app.world.spawn_empty();
    app.world.insert(node, RasterContour::default());
    let view = raster_contour_view();
    assert_eq!(view.name(), "RasterContour");
    assert_eq!(
        view.component_filter(),
        Some(crate::ecs::ComponentKey::of::<RasterContour>())
    );
    assert_eq!(view.priority(), Some(61));
    assert_eq!(
        view.invalidation(),
        crate::ui::view::ViewInvalidation::Visual
    );
    let render = view.render().unwrap();
    let rect = Rect::new(11, 17, 256, 256);
    let style = Style::default();
    for with_custom_font in [false, true, false, true] {
        let manager = prepared_manager(with_custom_font);
        let font = manager.resolve(UI.cache_key());
        let raster = font.raster(font.map_char('S').unwrap(), 56).unwrap();
        let region = raster.region.unwrap();
        let expected_calls = region.width() as usize * region.height() as usize;
        app.world.insert_resource(manager);
        for light in [false, true] {
            if light {
                app.world.insert_resource(Theme::light());
            } else {
                app.world.insert_resource(Theme::default());
            }
            for fail in [false, true] {
                for _ in 0..2 {
                    let mut renderer = Trace { calls: 0, fail };
                    let mut paint = PaintCtx::new(
                        &mut renderer,
                        &style,
                        &rect,
                        &rect,
                        crate::types::Transform::IDENTITY,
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
                    assert_eq!(renderer.calls, if fail { 1 } else { expected_calls });
                }
            }
        }
    }
}
