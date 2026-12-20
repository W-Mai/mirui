extern crate std;
use super::*;
use crate::prelude::Point;
use crate::render::canvas::Canvas;
use crate::render::paint::{GradientStop, GradientUnits, LinearGradient, SpreadMode};
use crate::render::path::Path;
use crate::render::texture::{ColorFormat, Texture};

fn linear_paint_obb() -> Paint {
    Paint::LinearGradient(LinearGradient {
        start: Point {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        end: Point {
            x: Fixed::ONE,
            y: Fixed::ONE,
        },
        stops: std::borrow::Cow::Owned(std::vec![
            GradientStop::new(Fixed::ZERO, Color::rgb(50, 120, 255)),
            GradientStop::new(Fixed::ONE, Color::rgb(255, 70, 90)),
        ]),
        spread: SpreadMode::Pad,
        units: GradientUnits::ObjectBoundingBox,
        transform: Transform::IDENTITY,
    })
}

#[test]
fn linear_object_bounding_box_maps_to_path_bbox() {
    let mut buf = std::vec![0u8; 64 * 64 * 4];
    let tex = Texture::new(&mut buf, 64, 64, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let clip = Rect::new(0, 0, 64, 64);

    let mut path = Path::new();
    path.move_to(Point {
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
    });
    path.line_to(Point {
        x: Fixed::from_int(50),
        y: Fixed::from_int(10),
    });
    path.line_to(Point {
        x: Fixed::from_int(50),
        y: Fixed::from_int(50),
    });
    path.line_to(Point {
        x: Fixed::from_int(10),
        y: Fixed::from_int(50),
    });
    path.close();

    let paint = linear_paint_obb();
    backend.fill_path(&path, &clip, &paint, 255, FillRule::EvenOdd);

    let tl = backend.target.read_pixels().unwrap().get_pixel(12, 12);
    let br = backend.target.read_pixels().unwrap().get_pixel(48, 48);
    std::eprintln!("tl={:?} br={:?}", tl, br);
    assert!(
        tl.b > tl.r,
        "top-left (near gradient start) should be blue-ish, got {:?}",
        tl
    );
    assert!(
        br.r > br.b,
        "bottom-right (near gradient end) should be red-ish, got {:?}",
        br
    );
}
