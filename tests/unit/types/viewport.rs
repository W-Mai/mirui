use super::*;

#[test]
fn coordinate_mapping_preserves_identity_and_scaled_rounding() {
    for scale in [
        Fixed::ZERO,
        Fixed::HALF,
        Fixed::ONE,
        Fixed::from_ratio(3, 2),
        Fixed::from_int(2),
    ] {
        let viewport = Viewport::new(128, 96, scale).with_logical_size(127, 95);
        let scale = viewport.scale();
        for x in [-1001, -6, -1, 0, 1, 6, 255] {
            for y in [-7, 0, 1, 129] {
                let point = Point::new(Fixed::from_ratio(x, 4), Fixed::from_ratio(y, 4));
                assert_eq!(
                    viewport.point_to_physical(point),
                    Point::new(point.x * scale, point.y * scale)
                );
                assert_eq!(
                    viewport.point_to_logical(point),
                    Point::new(point.x / scale, point.y / scale)
                );
                for width in [Fixed::ZERO, Fixed::HALF, Fixed::from_ratio(41, 2)] {
                    let rect = Rect::new(point.x, point.y, width, Fixed::from_ratio(31, 2));
                    assert_eq!(
                        viewport.rect_to_physical(rect),
                        Rect::new(
                            rect.x * scale,
                            rect.y * scale,
                            rect.w * scale,
                            rect.h * scale
                        )
                    );
                    assert_eq!(
                        viewport.rect_to_physical_pixel_bounds(rect),
                        (
                            (rect.x * scale).to_int(),
                            (rect.y * scale).to_int(),
                            ((rect.x + rect.w) * scale).ceil().to_int(),
                            ((rect.y + rect.h) * scale).ceil().to_int(),
                        )
                    );
                }
            }
        }
        for rect in [
            PhysicalRect::EMPTY,
            PhysicalRect::new(1, 3, 17, 11).unwrap(),
            PhysicalRect::from_size(128, 96),
        ] {
            let logical = viewport.logical_cover(rect);
            if rect.is_empty() {
                assert_eq!(logical, Rect::ZERO);
            } else if scale == Fixed::ONE {
                assert_eq!(
                    logical,
                    Rect::new(rect.x(), rect.y(), rect.width(), rect.height())
                );
                assert_eq!(viewport.physical_rect(logical), Some(rect));
            } else {
                let (left, top, right, bottom) = viewport.rect_to_physical_pixel_bounds(logical);
                assert!(left <= i32::from(rect.x()) && top <= i32::from(rect.y()));
                assert!(right >= i32::from(rect.right()) && bottom >= i32::from(rect.bottom()));
            }
        }
    }
}

#[test]
fn zero_scale_is_normalized_to_one() {
    let t = Viewport::new(100, 50, Fixed::ZERO);
    assert_eq!(t.scale(), Fixed::ONE);
    assert_eq!(t.logical_size(), (100, 50));
}

#[test]
fn logical_size_divides_physical() {
    let t = Viewport::new(200, 100, Fixed::from_int(2));
    assert_eq!(t.logical_size(), (100, 50));
}

#[test]
fn explicit_logical_size_survives_quantized_scale() {
    let scale = Fixed::from_ratio(766, 256);
    let inferred = Viewport::new(1436, 958, scale);
    assert_eq!(inferred.logical_size(), (479, 320));
    let explicit = inferred.with_logical_size(480, 320);
    assert_eq!(explicit.logical_size(), (480, 320));
    assert_eq!(explicit.physical_size(), (1436, 958));
    assert_eq!(explicit.scale(), scale);
}

#[test]
fn logical_size_saturates_instead_of_wrapping() {
    let t = Viewport::new(u16::MAX, u16::MAX, Fixed::from_ratio(1, 2));
    assert_eq!(t.logical_size(), (u16::MAX, u16::MAX));
}

#[test]
fn point_roundtrip_within_fixed_precision() {
    let t = Viewport::new(200, 100, Fixed::from_int(2));
    let p = Point {
        x: Fixed::from_int(10),
        y: Fixed::from_int(20),
    };
    let phys = t.point_to_physical(p);
    assert_eq!(phys.x, Fixed::from_int(20));
    assert_eq!(phys.y, Fixed::from_int(40));
    let back = t.point_to_logical(phys);
    assert_eq!(back, p);
}

#[test]
fn rect_bounds_ceil_bottom_right() {
    let t = Viewport::new(200, 100, Fixed::from_f32(1.5));
    let r = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::from_int(10),
        h: Fixed::from_int(10),
    };
    let (x0, y0, x1, y1) = t.rect_to_physical_pixel_bounds(r);
    assert_eq!((x0, y0), (0, 0));
    assert_eq!((x1, y1), (15, 15));
}

#[test]
fn clipped_readback_rect_uses_whole_physical_pixels() {
    let viewport = Viewport::new(12, 12, Fixed::from_f32(1.5));
    let logical = Rect::new(
        Fixed::from_f32(1.25),
        Fixed::ZERO,
        Fixed::from_f32(2.5),
        Fixed::ONE,
    );
    assert_eq!(
        viewport.physical_rect_in(logical, 12, 12),
        PhysicalRect::new(1, 0, 5, 2)
    );
    assert_eq!(
        viewport.physical_rect_in(Rect::new(-2, 6, 5, 4), 12, 8),
        None
    );
}

#[test]
fn physical_rect_clips_negative_fractional_edges_once() {
    let viewport = Viewport::new(20, 12, Fixed::from_f32(1.5));
    assert_eq!(
        viewport.physical_rect(Rect::new(-1.25, 1.25, 4.0, 2.5)),
        PhysicalRect::new(0, 1, 5, 5)
    );
}

#[test]
fn physical_rect_quantization_is_stable_across_scales() {
    let logical = Rect::new(
        Fixed::from_ratio(-1, 4),
        Fixed::from_ratio(5, 4),
        Fixed::from_ratio(7, 2),
        Fixed::from_ratio(9, 4),
    );
    let cases = [
        (
            Viewport::new(20, 20, Fixed::ONE),
            PhysicalRect::new(0, 1, 4, 3),
        ),
        (
            Viewport::new(30, 30, Fixed::from_ratio(3, 2)),
            PhysicalRect::new(0, 1, 5, 5),
        ),
        (
            Viewport::new(40, 40, Fixed::from_int(2)),
            PhysicalRect::new(0, 2, 7, 5),
        ),
    ];
    for (viewport, expected) in cases {
        assert_eq!(viewport.physical_rect(logical), expected);
    }
}

#[test]
fn empty_logical_regions_never_expand_to_physical_pixels() {
    for scale in [Fixed::ONE, Fixed::from_ratio(3, 2), Fixed::from_int(2)] {
        let viewport = Viewport::new(32, 32, scale);
        for (width, height) in [(0, 4), (4, 0), (-1, 4), (4, -1)] {
            let region = Rect::new(
                Fixed::from_ratio(1, 4),
                Fixed::from_ratio(1, 4),
                width,
                height,
            );
            assert_eq!(viewport.physical_rect(region), None);
        }
    }
}
