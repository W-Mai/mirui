use super::blit_fast::{blit_1to1_fast, blit_2to2_fast, blit_dda, blit_generic_slow};
use super::*;
use crate::render::RenderResource;
use crate::render::texture::ColorFormat;
use alloc::vec;

fn run_composite_blit(
    src_rgba: [u8; 4],
    dst_rgba: [u8; 4],
    composite: CompositeMode,
    opa: u8,
) -> Color {
    let mut src_buf = std::vec![src_rgba[0], src_rgba[1], src_rgba[2], src_rgba[3]];
    let src_tex =
        Texture::new(&mut src_buf, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_buf = std::vec![dst_rgba[0], dst_rgba[1], dst_rgba[2], dst_rgba[3]];
    let mut backend = SwRenderer::new(
        Texture::new(&mut dst_buf, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    backend.viewport = Viewport::new(1, 1, Fixed::ONE);

    let cmd = DrawCommand::Blit {
        pos: Point::ZERO,
        size: Point {
            x: Fixed::from_int(1),
            y: Fixed::from_int(1),
        },
        transform: Transform::IDENTITY,
        quad: None,
        texture: &src_tex,
        src_rect: None,
        opa,
        radius: Fixed::ZERO,
        composite,
    };
    backend.draw(&cmd, &Rect::new(0, 0, 1, 1));
    backend.target.read_pixels().unwrap().get_pixel(0, 0)
}

mod blits_and_strokes;
mod compositing_and_projection;
mod raster_and_paths;
mod rasterizer_ops;
