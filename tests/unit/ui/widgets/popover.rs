use super::*;

#[test]
fn compute_placement_flips_and_clamps_within_viewport() {
    let viewport = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(100),
    );
    // Anchor near bottom-right corner forces BottomStart to flip to TopStart and clamp X.
    let anchor = Rect::new(
        Fixed::from_int(170),
        Fixed::from_int(85),
        Fixed::from_int(20),
        Fixed::from_int(10),
    );
    let (pos, chosen) = compute_placement(
        anchor,
        Fixed::from_int(60),
        Fixed::from_int(30),
        viewport,
        Placement::BottomStart,
        Fixed::from_int(4),
        true,
        true,
    );
    assert_eq!(chosen, Placement::TopStart);
    assert!(pos.x >= viewport.x && pos.x + Fixed::from_int(60) <= viewport.w);
    assert!(pos.y >= viewport.y && pos.y + Fixed::from_int(30) <= viewport.h);
    assert_eq!(pos.x, Fixed::from_int(140));
    assert_eq!(pos.y, Fixed::from_int(51));

    // Disabled flip keeps requested placement while still clamping to viewport.
    let (clamped_pos, kept) = compute_placement(
        anchor,
        Fixed::from_int(60),
        Fixed::from_int(30),
        viewport,
        Placement::BottomStart,
        Fixed::from_int(4),
        false,
        true,
    );
    assert_eq!(kept, Placement::BottomStart);
    assert_eq!(clamped_pos.x, Fixed::from_int(140));
    assert_eq!(clamped_pos.y, Fixed::from_int(70));
}
