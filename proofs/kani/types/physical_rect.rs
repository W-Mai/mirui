use super::PhysicalRect;

fn contains_pixel(rect: PhysicalRect, px: u16, py: u16) -> bool {
    !rect.is_empty() && px >= rect.x() && px < rect.right() && py >= rect.y() && py < rect.bottom()
}

#[kani::proof]
fn proof_physical_rect_new_no_overflow() {
    let x: u16 = kani::any();
    let y: u16 = kani::any();
    let width: u16 = kani::any();
    let height: u16 = kani::any();

    let x_end = u32::from(x) + u32::from(width);
    let y_end = u32::from(y) + u32::from(height);
    let fits = x_end <= u32::from(u16::MAX) && y_end <= u32::from(u16::MAX);

    match PhysicalRect::new(x, y, width, height) {
        Some(rect) => {
            assert!(fits);
            assert_eq!(u32::from(rect.right()), x_end);
            assert_eq!(u32::from(rect.bottom()), y_end);
        }
        None => {
            assert!(!fits);
        }
    }
}

#[kani::proof]
fn proof_physical_rect_intersection_and_union_containment() {
    let ax: u16 = kani::any();
    let ay: u16 = kani::any();
    let aw: u16 = kani::any();
    let ah: u16 = kani::any();
    let Some(a) = PhysicalRect::new(ax, ay, aw, ah) else {
        return;
    };

    let bx: u16 = kani::any();
    let by: u16 = kani::any();
    let bw: u16 = kani::any();
    let bh: u16 = kani::any();
    let Some(b) = PhysicalRect::new(bx, by, bw, bh) else {
        return;
    };

    let px: u16 = kani::any();
    let py: u16 = kani::any();

    // Intersection is exact on pixel membership and commutative.
    let inter = a.intersection(b);
    assert_eq!(inter, b.intersection(a));
    let in_inter = inter.is_some_and(|r| contains_pixel(r, px, py));
    assert_eq!(
        in_inter,
        contains_pixel(a, px, py) && contains_pixel(b, px, py)
    );
    if let Some(r) = inter {
        assert!(!r.is_empty());
        assert!(r.x() >= a.x() && r.x() >= b.x());
        assert!(r.y() >= a.y() && r.y() >= b.y());
        assert!(r.right() <= a.right() && r.right() <= b.right());
        assert!(r.bottom() <= a.bottom() && r.bottom() <= b.bottom());
    }

    // Union never overflows and always covers every pixel from either input.
    let union = a.union(b);
    let _ = (union.right(), union.bottom());
    if contains_pixel(a, px, py) || contains_pixel(b, px, py) {
        assert!(contains_pixel(union, px, py));
    }
    if !a.is_empty() && !b.is_empty() {
        assert_eq!(union, b.union(a));
    }
}
