use super::BandStripIter;
use crate::types::PhysicalRect;

fn contains_pixel(rect: PhysicalRect, px: u16, py: u16) -> bool {
    !rect.is_empty() && px >= rect.x() && px < rect.right() && py >= rect.y() && py < rect.bottom()
}

#[kani::proof]
fn proof_band_strip_iter_no_overflow_and_bounds() {
    let x: u16 = kani::any();
    let y: u16 = kani::any();
    // Cover zero, unit, prime, screen, and u16::MAX widths while keeping CBMC's
    // 64-bit `cap_pixels / width` divisor tractable (unbounded widths are proved in Verus).
    let width = match kani::any::<u8>() % 6 {
        0 => 0,
        1 => 1,
        2 => 7,
        3 => 37,
        4 => 320,
        _ => u16::MAX,
    };
    let height: u16 = kani::any();
    let Some(area) = PhysicalRect::new(x, y, width, height) else {
        return;
    };
    let cap_pixels: usize = kani::any();

    let mut iter = BandStripIter::new(area, cap_pixels);
    let first = iter.next_strip();
    if area.is_empty() || cap_pixels == 0 {
        assert!(first.is_none());
        assert!(iter.next_strip().is_none());
        return;
    }

    let strip = first.expect("non-empty area with positive capacity yields at least one strip");
    assert!(!strip.is_empty());
    assert!(strip.x() >= area.x() && strip.right() <= area.right());
    assert!(strip.y() >= area.y() && strip.bottom() <= area.bottom());
    assert!(usize::from(strip.width()) * usize::from(strip.height()) <= cap_pixels);

    if let Some(second) = iter.next_strip() {
        assert!(!second.is_empty());
        assert!(second.x() >= area.x() && second.right() <= area.right());
        assert!(second.y() >= area.y() && second.bottom() <= area.bottom());
        assert!(usize::from(second.width()) * usize::from(second.height()) <= cap_pixels);
        assert!(strip.intersection(second).is_none());
    }
}

#[kani::proof]
#[kani::unwind(18)]
fn proof_band_strip_iter_exact_partition_small() {
    let x: u16 = kani::any();
    let y: u16 = kani::any();
    let width: u16 = kani::any();
    let height: u16 = kani::any();
    kani::assume(width <= 4 && height <= 4);
    let Some(area) = PhysicalRect::new(x, y, width, height) else {
        return;
    };
    let cap_pixels: usize = kani::any();
    kani::assume(cap_pixels <= 20 || cap_pixels == usize::MAX);

    let mut iter = BandStripIter::new(area, cap_pixels);
    if area.is_empty() || cap_pixels == 0 {
        assert!(iter.next_strip().is_none());
        return;
    }

    // Universally quantified query pixel inside `area`.
    let qdx: u16 = kani::any();
    let qdy: u16 = kani::any();
    kani::assume(qdx < width && qdy < height);
    let qx = x + qdx;
    let qy = y + qdy;

    let mut hits: u8 = 0;
    let mut total_pixels: usize = 0;
    while let Some(strip) = iter.next_strip() {
        assert!(!strip.is_empty());
        assert!(strip.x() >= area.x() && strip.right() <= area.right());
        assert!(strip.y() >= area.y() && strip.bottom() <= area.bottom());
        let strip_px = usize::from(strip.width()) * usize::from(strip.height());
        assert!(strip_px >= 1 && strip_px <= cap_pixels);
        total_pixels += strip_px;
        if contains_pixel(strip, qx, qy) {
            hits += 1;
        }
    }

    assert!(iter.next_strip().is_none());
    assert_eq!(total_pixels, usize::from(width) * usize::from(height));
    assert_eq!(hits, 1);
}
