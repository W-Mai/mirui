extern crate std;
use super::*;
use crate::render::sw::SwRenderer;
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Color, Dimension, Viewport};
use crate::ui::layout::LayoutStyle;
use crate::ui::{Children, Hidden, Parent, Style, Widget};

fn spawn(world: &mut World, parent: Option<Entity>, style: Style) -> Entity {
    let e = world.spawn_empty();
    world.insert(e, Widget::default());
    world.insert(e, style);
    if let Some(p) = parent {
        world.insert(e, Parent(p));
        if let Some(c) = world.get_mut::<Children>(p) {
            c.0.push(e);
        } else {
            world.insert(p, Children(std::vec![e]));
        }
    }
    e
}

fn make_world() -> World {
    crate::app::App::headless(64, 64).world
}

#[test]
fn hidden_widget_does_not_paint() {
    let mut world = make_world();
    let root = spawn(
        &mut world,
        None,
        Style {
            bg_color: Some(Color::rgb(0, 0, 0).into()),
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(32)),
                height: Dimension::Px(Fixed::from_int(32)),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let child = spawn(
        &mut world,
        Some(root),
        Style {
            bg_color: Some(Color::rgb(255, 0, 0).into()),
            layout: LayoutStyle {
                width: Dimension::Px(Fixed::from_int(32)),
                height: Dimension::Px(Fixed::from_int(32)),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    world.insert(child, Hidden);

    let mut buf = std::vec![0u8; 32 * 32 * 4];
    let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(tex);
    let viewport = Viewport::new(32, 32, Fixed::ONE);
    super::render(&world, root, &viewport, &mut renderer).unwrap();

    for x in 0..32 {
        let c = renderer.target.read_pixels().unwrap().get_pixel(x, 16);
        assert_eq!(
            c.r, 0,
            "x={x} should be root bg (black), Hidden child leaked red ({})",
            c.r
        );
    }
}

struct FillCountingRenderer<'a> {
    inner: SwRenderer<'a>,
    fills: usize,
}

impl crate::render::Renderer for FillCountingRenderer<'_> {
    type TargetState = ();

    fn route(
        &self,
        request: &crate::render::DrawRequest<'_, '_>,
    ) -> Result<crate::render::RenderRoute, crate::render::RenderError> {
        self.inner.route(request)
    }

    fn submit(
        &mut self,
        draw: &crate::render::PreparedDraw<'_>,
    ) -> Result<(), crate::render::RenderError> {
        if matches!(
            draw.request().command,
            crate::render::DrawCommand::Fill { .. }
        ) {
            self.fills += 1;
        }
        self.inner.submit(draw)
    }

    fn flush(&mut self) -> Result<(), crate::render::RenderError> {
        self.inner.flush()
    }

    fn output_scale(&self) -> Fixed {
        self.inner.output_scale()
    }
}

#[test]
fn opaque_first_child_culls_occluded_parent_style_fill_only_when_safe() {
    let run = |child_color: Color, child_radius: Fixed| {
        let mut world = make_world();
        let root = spawn(
            &mut world,
            None,
            Style {
                bg_color: Some(Color::rgb(10, 20, 30).into()),
                layout: LayoutStyle {
                    width: Dimension::Px(Fixed::from_int(32)),
                    height: Dimension::Px(Fixed::from_int(32)),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        spawn(
            &mut world,
            Some(root),
            Style {
                bg_color: Some(child_color.into()),
                border_radius: child_radius,
                layout: LayoutStyle {
                    width: Dimension::Px(Fixed::from_int(32)),
                    height: Dimension::Px(Fixed::from_int(32)),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let mut buf = std::vec![0u8; 32 * 32 * 4];
        let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut renderer = FillCountingRenderer {
            inner: SwRenderer::new(tex),
            fills: 0,
        };
        let viewport = Viewport::new(32, 32, Fixed::ONE);
        super::render(&world, root, &viewport, &mut renderer).unwrap();
        let corner = renderer.inner.target.read_pixels().unwrap().get_pixel(0, 0);
        let center = renderer
            .inner
            .target
            .read_pixels()
            .unwrap()
            .get_pixel(16, 16);
        (renderer.fills, corner, center)
    };

    // Opaque, unrounded full-cover child: parent's Style Fill is occluded and skipped.
    let (fills, corner, center) = run(Color::rgb(200, 100, 50), Fixed::ZERO);
    assert_eq!(fills, 1, "occluded parent Style Fill should be culled");
    assert_eq!(corner, Color::rgb(200, 100, 50));
    assert_eq!(center, Color::rgb(200, 100, 50));

    // Translucent child: parent's Fill must still run so alpha blends over parent bg.
    let (fills, _, center) = run(Color::rgba(200, 100, 50, 128), Fixed::ZERO);
    assert_eq!(fills, 2, "translucent child must not cull parent Fill");
    assert!(center.r > 50 && center.r < 180);

    // Rounded child: parent's Fill must still run so corner pixels keep parent bg.
    let (fills, corner, _) = run(Color::rgb(200, 100, 50), Fixed::from_int(8));
    assert_eq!(fills, 2, "rounded child must not cull parent Fill");
    assert_eq!(corner, Color::rgb(10, 20, 30));
}
