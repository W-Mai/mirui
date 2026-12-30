use super::*;

#[test]
fn inscribed_safe_area_unifies_all_six_display_geometries() {
    assert_eq!(
        DisplayContour::new(Fixed::from_int(240), Fixed::from_int(240), Fixed::ZERO)
            .inscribed_safe_area(),
        SafeAreaInsets::ZERO
    );

    let rounded_square = DisplayContour::new(
        Fixed::from_int(240),
        Fixed::from_int(240),
        Fixed::from_int(28),
    )
    .inscribed_safe_area();
    assert_eq!(rounded_square.top, rounded_square.left);
    assert_eq!(rounded_square.top, rounded_square.bottom);
    assert_eq!(rounded_square.top, rounded_square.right);
    assert!(rounded_square.top > Fixed::from_int(8) && rounded_square.top < Fixed::from_int(9));

    let circle = DisplayContour::new(
        Fixed::from_int(240),
        Fixed::from_int(240),
        Fixed::from_int(200),
    );
    assert_eq!(circle.radius, Fixed::from_int(120));
    let cs = circle.inscribed_safe_area();
    assert_eq!(cs.top, cs.left);
    assert!(cs.top > Fixed::from_int(35) && cs.top < Fixed::from_int(36));

    let vrun = DisplayContour::new(
        Fixed::from_int(200),
        Fixed::from_int(360),
        Fixed::from_int(100),
    )
    .inscribed_safe_area();
    assert!(vrun.left >= Fixed::from_int(15) && vrun.left <= Fixed::from_int(16));
    assert!(vrun.top >= Fixed::from_int(46) && vrun.top <= Fixed::from_int(47));
    let area = (Fixed::from_int(200) - vrun.left * 2).to_int()
        * (Fixed::from_int(360) - vrun.top * 2).to_int();
    assert!(area > 44_500, "vertical runway inscribed area = {area}");

    let hrun = DisplayContour::new(
        Fixed::from_int(360),
        Fixed::from_int(180),
        Fixed::from_int(90),
    )
    .inscribed_safe_area();
    assert!((hrun.left - Fixed::from_int(45)).abs() <= Fixed::from_bits(8));
    assert!(hrun.top >= Fixed::from_int(12) && hrun.top < Fixed::from_int(13));
    assert_eq!(hrun.top, hrun.bottom);
    assert_eq!(hrun.left, hrun.right);

    let phone = DisplayContour::new(
        Fixed::from_int(230),
        Fixed::from_int(420),
        Fixed::from_int(36),
    )
    .inscribed_safe_area();
    assert!((phone.left - Fixed::from_f32(4.78)).abs() <= Fixed::from_f32(0.05));
    assert!((phone.top - Fixed::from_f32(18.07)).abs() <= Fixed::from_f32(0.05));

    for (w, h, r) in [
        (240, 240, 28),
        (240, 240, 120),
        (200, 360, 100),
        (360, 180, 90),
        (230, 420, 36),
        (390, 844, 55),
        (5000, 5000, 2500),
        (6000, 3000, 1500),
    ] {
        let c = DisplayContour::new(Fixed::from_int(w), Fixed::from_int(h), Fixed::from_int(r));
        let ins = c.inscribed_safe_area();
        let rx = (c.radius - ins.left).to_bits() as i64;
        let ry = (c.radius - ins.top).to_bits() as i64;
        let rr = c.radius.to_bits() as i64;
        assert!(
            rx * rx + ry * ry <= rr * rr,
            "corner escaped display arc on {w}x{h} R={r}"
        );
    }
}

#[test]
fn contour_chord_cap_and_rounded_child_clearance_are_exact_and_conservative() {
    let circle = DisplayContour::new(
        Fixed::from_int(240),
        Fixed::from_int(240),
        Fixed::from_int(120),
    );
    let margin = Fixed::from_int(4);

    let cap_y = circle.cap_inset_y(Fixed::from_int(66), margin);
    assert!(cap_y >= Fixed::from_int(8) && cap_y <= Fixed::from_int(10));
    let dx = Fixed::from_int(33).to_bits() as i64;
    let dy = (circle.radius - cap_y).to_bits() as i64;
    let reff = (circle.radius - margin).to_bits() as i64;
    assert!(dx * dx + dy * dy <= reff * reff);

    let sharp = circle.horizontal_inset(
        Fixed::from_int(16),
        Fixed::from_int(52),
        margin,
        Fixed::ZERO,
    );
    let pill = circle.horizontal_inset(
        Fixed::from_int(16),
        Fixed::from_int(52),
        margin,
        Fixed::from_int(18),
    );
    assert!(
        pill < sharp,
        "rounded pill ({pill:?}) must fit wider than sharp box ({sharp:?})"
    );
    let px = (circle.radius - (pill + Fixed::from_int(18))).to_bits() as i64;
    let py = (circle.radius - (Fixed::from_int(16) + Fixed::from_int(18))).to_bits() as i64;
    let r_pill = (circle.radius - margin - Fixed::from_int(18)).to_bits() as i64;
    assert!(px * px + py * py <= r_pill * r_pill);

    assert_eq!(
        circle.horizontal_inset(
            Fixed::from_int(120),
            Fixed::from_int(120),
            margin,
            Fixed::ZERO,
        ),
        margin
    );

    let hrun = DisplayContour::new(
        Fixed::from_int(360),
        Fixed::from_int(180),
        Fixed::from_int(90),
    );
    assert_eq!(
        hrun.vertical_inset(
            Fixed::from_int(100),
            Fixed::from_int(260),
            margin,
            Fixed::ZERO,
        ),
        margin
    );
    assert!(
        hrun.vertical_inset(
            Fixed::from_int(20),
            Fixed::from_int(70),
            margin,
            Fixed::ZERO,
        ) > Fixed::from_int(25)
    );

    // Extreme-domain and unnormalized struct-literal safety (no overflow/panic across Fixed range).
    let unnormalized = DisplayContour {
        width: Fixed::from_int(240),
        height: Fixed::from_int(240),
        radius: Fixed::from_int(500),
    };
    assert_eq!(
        unnormalized.inscribed_safe_area(),
        circle.inscribed_safe_area()
    );

    let giant = DisplayContour::new(
        Fixed::from_int(6_000_000),
        Fixed::from_int(6_000_000),
        Fixed::from_int(3_000_000),
    );
    let g_safe = giant.inscribed_safe_area();
    assert!(g_safe.top > Fixed::from_int(800_000) && g_safe.top < Fixed::from_int(950_000));
    let rx = (giant.radius - g_safe.left).to_bits() as i128;
    let ry = (giant.radius - g_safe.top).to_bits() as i128;
    let rr = giant.radius.to_bits() as i128;
    assert!(rx * rx + ry * ry <= rr * rr);
    let _ = giant.horizontal_inset(
        Fixed::MIN,
        Fixed::MAX,
        Fixed::from_int(10),
        Fixed::from_int(100),
    );
    let _ = giant.vertical_inset(
        Fixed::MIN,
        Fixed::MAX,
        Fixed::from_int(10),
        Fixed::from_int(100),
    );
    let _ = giant.cap_inset_y(Fixed::MAX, Fixed::from_int(10));
    let _ = giant.chord_width(Fixed::from_int(3_000_000), Fixed::from_int(10));

    let max_c = DisplayContour::new(Fixed::MAX, Fixed::MAX, Fixed::MAX);
    let _ = max_c.inscribed_safe_area();
    let _ = max_c.horizontal_inset(Fixed::ZERO, Fixed::MAX, Fixed::ZERO, Fixed::ZERO);
}
