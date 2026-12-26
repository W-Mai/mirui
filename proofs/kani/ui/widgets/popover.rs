use super::{Fixed, Placement, Rect, compute_placement};

fn any_bounded_fixed(min_px: i16, max_px: i16) -> Fixed {
    let v: i16 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

fn any_placement() -> Placement {
    let tag: u8 = kani::any();
    kani::assume(tag < 12);
    match tag {
        0 => Placement::BottomStart,
        1 => Placement::BottomCenter,
        2 => Placement::BottomEnd,
        3 => Placement::TopStart,
        4 => Placement::TopCenter,
        5 => Placement::TopEnd,
        6 => Placement::RightStart,
        7 => Placement::RightCenter,
        8 => Placement::RightEnd,
        9 => Placement::LeftStart,
        10 => Placement::LeftCenter,
        _ => Placement::LeftEnd,
    }
}

#[kani::proof]
fn proof_popover_compute_placement_viewport_containment_and_panic_free() {
    let anchor = Rect::new(
        any_bounded_fixed(-512, 2048),
        any_bounded_fixed(-512, 2048),
        any_bounded_fixed(0, 512),
        any_bounded_fixed(0, 512),
    );
    let viewport = Rect::new(
        any_bounded_fixed(-512, 512),
        any_bounded_fixed(-512, 512),
        any_bounded_fixed(0, 2048),
        any_bounded_fixed(0, 2048),
    );
    let popover_w = any_bounded_fixed(0, 2048);
    let popover_h = any_bounded_fixed(0, 2048);
    let placement = any_placement();
    let offset = any_bounded_fixed(-32, 128);
    let flip: bool = kani::any();
    let clamp: bool = kani::any();

    let (pos, chosen) = compute_placement(
        anchor, popover_w, popover_h, viewport, placement, offset, flip, clamp,
    );

    if !flip {
        assert_eq!(chosen, placement);
    } else {
        assert!(chosen == placement || chosen == placement.flipped());
    }

    if clamp {
        assert!(pos.x >= viewport.x);
        assert!(pos.y >= viewport.y);
        if popover_w <= viewport.w {
            assert!(pos.x + popover_w <= viewport.x + viewport.w);
        }
        if popover_h <= viewport.h {
            assert!(pos.y + popover_h <= viewport.y + viewport.h);
        }
    }
}
