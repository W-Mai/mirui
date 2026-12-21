use super::*;

#[test]
fn stroke_geometry_stays_in_static_storage() {
    assert!(LINE.is_borrowed());
    assert!(ELBOW.is_borrowed());
}

#[test]
fn logical_canvas_scales_and_centers_inside_phone_bounds() {
    let rect = Rect {
        x: Fixed::from_int(10),
        y: Fixed::from_int(20),
        w: Fixed::from_int(320),
        h: Fixed::from_int(568),
    };
    let transform = crate::gallery::fit_logical_canvas(
        rect,
        Transform::IDENTITY,
        LOGICAL_WIDTH,
        LOGICAL_HEIGHT,
    );
    assert_eq!(transform.m00, Fixed::from_ratio(2, 3));
    assert_eq!(transform.m11, Fixed::from_ratio(2, 3));
    let top_left = transform.apply_point(Point::ZERO);
    let bottom_right = transform.apply_point(Point::new(
        Fixed::from_int(LOGICAL_WIDTH),
        Fixed::from_int(LOGICAL_HEIGHT),
    ));
    assert!(top_left.x >= rect.x && top_left.y >= rect.y);
    assert!(bottom_right.x <= rect.x + rect.w);
    assert!(bottom_right.y <= rect.y + rect.h);
    assert!(
        ((top_left.x - rect.x) - (rect.x + rect.w - bottom_right.x)).abs()
            <= Fixed::from_ratio(1, 256),
    );
    assert!(
        ((top_left.y - rect.y) - (rect.y + rect.h - bottom_right.y)).abs()
            <= Fixed::from_ratio(1, 256),
    );
}
