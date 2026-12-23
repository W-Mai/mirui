use super::{dirty_rect, extract_region};
use crate::types::{Fixed, Rect};

#[kani::proof]
fn proof_dirty_rect_sound_and_minimal() {
    let prev: [u8; 3 * 3 * 4] = kani::any();
    let curr: [u8; 3 * 3 * 4] = kani::any();
    let rect = dirty_rect(&prev, &curr, 3, 3);

    let mut any_diff = false;
    for i in 0..prev.len() {
        if prev[i] != curr[i] {
            any_diff = true;
        }
    }

    match rect {
        None => {
            assert!(!any_diff);
        }
        Some(r) => {
            assert!(any_diff);
            let (x0, y0, x1, y1) = r.pixel_bounds();
            assert!(0 <= x0 && x0 < x1 && x1 <= 3);
            assert!(0 <= y0 && y0 < y1 && y1 <= 3);

            let mut hit_left = false;
            let mut hit_right = false;
            let mut hit_top = false;
            let mut hit_bot = false;
            for y in 0..3i32 {
                for x in 0..3i32 {
                    let off = (y as usize * 3 + x as usize) * 4;
                    let differs = prev[off..off + 4] != curr[off..off + 4];
                    if differs {
                        assert!(x >= x0 && x < x1 && y >= y0 && y < y1);
                        if x == x0 {
                            hit_left = true;
                        }
                        if x == x1 - 1 {
                            hit_right = true;
                        }
                        if y == y0 {
                            hit_top = true;
                        }
                        if y == y1 - 1 {
                            hit_bot = true;
                        }
                    }
                }
            }
            assert!(hit_left && hit_right && hit_top && hit_bot);
        }
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_extract_region_never_panics_and_copies_exact_bytes() {
    let buf: [u8; 2 * 2 * 4] = kani::any();
    let x: i8 = kani::any();
    let y: i8 = kani::any();
    let w: i8 = kani::any();
    let h: i8 = kani::any();
    kani::assume((-1..=3).contains(&x) && (-1..=3).contains(&y));
    kani::assume((-1..=3).contains(&w) && (-1..=3).contains(&h));
    let rect = Rect {
        x: Fixed::from_int(i32::from(x)),
        y: Fixed::from_int(i32::from(y)),
        w: Fixed::from_int(i32::from(w)),
        h: Fixed::from_int(i32::from(h)),
    };

    let out_len: usize = kani::any();
    kani::assume(out_len <= 2 * 2 * 4);
    let mut out = [0x5Au8; 2 * 2 * 4];
    extract_region(&buf, 2, &rect, &mut out[..out_len]);

    let (x0, y0, x1, y1) = rect.pixel_bounds();
    if x0 >= 0 && y0 >= 0 && x1 > x0 && y1 > y0 && x1 <= 2 && y1 <= 2 {
        let rw = (x1 - x0) as usize * 4;
        let rh = (y1 - y0) as usize;
        if rw * rh <= out_len {
            let py: usize = kani::any();
            let px: usize = kani::any();
            kani::assume(py < rh && px < (x1 - x0) as usize);
            let src = ((y0 as usize + py) * 2 + x0 as usize + px) * 4;
            let dst = py * rw + px * 4;
            assert_eq!(out[dst..dst + 4], buf[src..src + 4]);
        }
    }
}
