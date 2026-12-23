use super::{PhysicalRect, Viewport};
use crate::types::{Fixed, Rect};

fn contains_phys(rect: PhysicalRect, px: u16, py: u16) -> bool {
    !rect.is_empty() && px >= rect.x() && px < rect.right() && py >= rect.y() && py < rect.bottom()
}

#[kani::proof]
fn proof_viewport_new_normalizes_non_positive_scale() {
    let w: u16 = kani::any();
    let h: u16 = kani::any();
    let scale_bits: i32 = kani::any();
    kani::assume(scale_bits <= 0);

    let vp = Viewport::new(w, h, Fixed::from_bits(scale_bits));
    assert_eq!(vp.scale(), Fixed::ONE);
    assert_eq!(vp.physical_size(), (w, h));
    assert_eq!(vp.logical_size(), (w, h));
}

#[kani::proof]
fn proof_viewport_physical_rect_bounded_and_covers_scaled() {
    let pw: u8 = kani::any();
    let ph: u8 = kani::any();
    kani::assume(pw <= 128 && ph <= 128);

    // Representative HiDPI & fractional scales (0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0).
    let scale_tag: u8 = kani::any();
    kani::assume(scale_tag < 7);
    let scale = match scale_tag {
        0 => Fixed::from_bits(128), // 0.5
        1 => Fixed::from_bits(192), // 0.75
        2 => Fixed::ONE,            // 1.0
        3 => Fixed::from_bits(320), // 1.25
        4 => Fixed::from_bits(384), // 1.5
        5 => Fixed::from_int(2),    // 2.0
        _ => Fixed::from_int(3),    // 3.0
    };

    let vp = Viewport::new(u16::from(pw), u16::from(ph), scale);

    let lx: i16 = kani::any();
    let ly: i16 = kani::any();
    let lw: i16 = kani::any();
    let lh: i16 = kani::any();
    kani::assume((-32 * 256..=128 * 256).contains(&i32::from(lx)));
    kani::assume((-32 * 256..=128 * 256).contains(&i32::from(ly)));
    kani::assume((-16 * 256..=128 * 256).contains(&i32::from(lw)));
    kani::assume((-16 * 256..=128 * 256).contains(&i32::from(lh)));
    let logical = Rect {
        x: Fixed::from_bits(i32::from(lx)),
        y: Fixed::from_bits(i32::from(ly)),
        w: Fixed::from_bits(i32::from(lw)),
        h: Fixed::from_bits(i32::from(lh)),
    };

    let phys = vp.physical_rect(logical);
    if let Some(p) = phys {
        assert!(!p.is_empty());
        assert!(p.right() <= u16::from(pw));
        assert!(p.bottom() <= u16::from(ph));
    }

    if logical.w > Fixed::ZERO && logical.h > Fixed::ZERO && pw > 0 && ph > 0 {
        let px: u8 = kani::any();
        let py: u8 = kani::any();
        kani::assume(px < pw && py < ph);
        let px_f = Fixed::from_int(i32::from(px));
        let py_f = Fixed::from_int(i32::from(py));

        // Any physical pixel intersecting the scaled logical span [x*s, (x+w)*s) x [y*s, (y+h)*s)
        // must be contained in `vp.physical_rect(logical)`.
        let sx0 = logical.x * scale;
        let sy0 = logical.y * scale;
        let sx1 = (logical.x + logical.w) * scale;
        let sy1 = (logical.y + logical.h) * scale;
        let overlaps_x = px_f + Fixed::ONE > sx0 && px_f < sx1;
        let overlaps_y = py_f + Fixed::ONE > sy0 && py_f < sy1;
        if overlaps_x && overlaps_y {
            let Some(p) = phys else {
                unreachable!("overlapping visible pixel must produce Some(PhysicalRect)");
            };
            assert!(contains_phys(p, u16::from(px), u16::from(py)));
        }
    }
}

#[kani::proof]
fn proof_viewport_logical_cover_galois_roundtrip_contains_physical() {
    let pw: u8 = kani::any();
    let ph: u8 = kani::any();
    kani::assume((1..=64).contains(&pw) && (1..=64).contains(&ph));

    // Arbitrary fractional Q24.8 scale in [0.5, 4.0] (all 897 distinct scale values).
    let scale_bits: u16 = kani::any();
    kani::assume((128..=1024).contains(&scale_bits));
    let scale = Fixed::from_bits(i32::from(scale_bits));

    let vp = Viewport::new(u16::from(pw), u16::from(ph), scale);

    let x: u8 = kani::any();
    let y: u8 = kani::any();
    let w: u8 = kani::any();
    let h: u8 = kani::any();
    kani::assume(w >= 1 && h >= 1);
    kani::assume(u16::from(x) + u16::from(w) <= u16::from(pw));
    kani::assume(u16::from(y) + u16::from(h) <= u16::from(ph));

    let phys = PhysicalRect::new(u16::from(x), u16::from(y), u16::from(w), u16::from(h)).unwrap();
    let logical = vp.logical_cover(phys);
    assert!(logical.w > Fixed::ZERO && logical.h > Fixed::ZERO);
    assert!(logical.is_aligned());

    // Galois closure: mapping physical -> logical_cover -> physical_rect must never drop any pixel.
    let Some(back) = vp.physical_rect(logical) else {
        unreachable!("non-empty in-bounds physical rect must roundtrip to Some");
    };
    assert!(back.x() <= phys.x());
    assert!(back.y() <= phys.y());
    assert!(back.right() >= phys.right());
    assert!(back.bottom() >= phys.bottom());
}
