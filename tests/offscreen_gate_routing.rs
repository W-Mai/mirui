use core::cell::RefCell;

use mirui::app::AppConfig;
use mirui::ecs::World;
use mirui::prelude::Dimension;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::{DrawCommand, DrawRequest, RenderError, RenderResource, RenderRoute, Renderer};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Fixed, Rect, Viewport};
use mirui::ui::layout::LayoutStyle;
use mirui::ui::offscreen::OffscreenRender;
use mirui::ui::{Children, Outputs, Style, WidgetTexture, render_system};

#[derive(Default)]
struct Counts {
    blit: usize,
    fill: usize,
}

struct MockOuter {
    supports_offscreen: bool,
    fail_blit: bool,
    counts: RefCell<Counts>,
}

impl Renderer for MockOuter {
    type TargetState = ();

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        if self.fail_blit && matches!(request.command, DrawCommand::Blit { .. }) {
            return Err(RenderError::ResourceLimit(RenderResource::Texture));
        }
        Ok(RenderRoute::Native)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        self.route(request)?;
        let mut c = self.counts.borrow_mut();
        match request.command {
            DrawCommand::Blit { .. } => c.blit += 1,
            DrawCommand::Fill { .. } => c.fill += 1,
            _ => {}
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        Ok(())
    }
    fn supports_offscreen(&self) -> bool {
        self.supports_offscreen
    }
    fn offscreen_format(&self) -> Option<ColorFormat> {
        if self.supports_offscreen {
            Some(ColorFormat::RGBA8888)
        } else {
            None
        }
    }
    fn sample_target_region(&self, _src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        Ok(None)
    }
    fn read_target_region(&self, _src: &Rect, _dst: &mut Texture) -> Result<(), RenderError> {
        Ok(())
    }
    fn modify_target_region(
        &mut self,
        _src: &Rect,
        _f: &mut dyn FnMut(&mut Texture) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        Ok(false)
    }
}

fn make_world(with_outputs: bool) -> (World, mirui::ecs::Entity) {
    let app = mirui::app::App::builder(FramebufSurface::headless(64, 64))
        .with_config(
            AppConfig::default().with_offscreen_pool_budget(if with_outputs {
                64 * 1024
            } else {
                0
            }),
        )
        .build();
    let mut world = app.world;

    let panel = world.spawn((
        mirui::ui::Widget::default(),
        Style {
            bg_color: Some(Color::rgb(255, 0, 0).into()),
            layout: LayoutStyle {
                width: Dimension::px(32),
                height: Dimension::px(32),
                ..Default::default()
            },
            ..Default::default()
        },
        Children(Vec::new()),
    ));
    world.insert(panel, OffscreenRender::default());
    (world, panel)
}

#[test]
fn gate_flip_routes_offscreen_to_blit_on_non_sw_outer() {
    let (world, panel) = make_world(true);
    let mut outer = MockOuter {
        supports_offscreen: true,
        fail_blit: false,
        counts: RefCell::new(Counts::default()),
    };
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    render_system::render(&world, panel, &viewport, &mut outer).unwrap();

    let c = outer.counts.borrow();
    assert_eq!(c.blit, 1, "outer should receive exactly one blit-back");
    assert_eq!(c.fill, 0, "subtree fills should NOT reach outer");
}

#[test]
fn gate_off_falls_through_to_inline_render() {
    let (world, panel) = make_world(false);
    let mut outer = MockOuter {
        supports_offscreen: false,
        fail_blit: false,
        counts: RefCell::new(Counts::default()),
    };
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    render_system::render(&world, panel, &viewport, &mut outer).unwrap();

    let c = outer.counts.borrow();
    assert_eq!(c.blit, 0, "inline path emits no blit-back");
    assert!(c.fill >= 1, "subtree fills reach outer inline");
}

#[test]
fn output_resource_routes_supported_offscreen_rendering() {
    let (mut world, panel) = make_world(false);
    world.insert_resource(Outputs::<WidgetTexture>::with_budget(64 * 1024));
    let mut outer = MockOuter {
        supports_offscreen: true,
        fail_blit: false,
        counts: RefCell::new(Counts::default()),
    };
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    render_system::render(&world, panel, &viewport, &mut outer).unwrap();

    let c = outer.counts.borrow();
    assert_eq!(c.blit, 1);
}

#[test]
fn offscreen_blit_failure_reaches_render_caller() {
    let (world, panel) = make_world(true);
    let mut outer = MockOuter {
        supports_offscreen: true,
        fail_blit: true,
        counts: RefCell::new(Counts::default()),
    };
    let viewport = Viewport::new(64, 64, Fixed::ONE);

    assert_eq!(
        render_system::render(&world, panel, &viewport, &mut outer),
        Err(RenderError::ResourceLimit(RenderResource::Texture))
    );
    assert_eq!(outer.counts.borrow().blit, 0);
    assert!(
        world
            .resource::<Outputs<WidgetTexture>>()
            .unwrap()
            .get(panel)
            .is_some(),
        "failed composition does not roll back the completed output"
    );
}
