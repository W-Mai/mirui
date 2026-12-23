use super::constrain_physical_clip;
use crate::types::{Fixed, PhysicalRect, Rect};

#[kani::proof]
fn proof_constrain_physical_clip_soundness() {
    let cx: i16 = kani::any();
    let cy: i16 = kani::any();
    let cw: i16 = kani::any();
    let ch: i16 = kani::any();
    kani::assume(cw >= -1000 && cw <= 4096 && ch >= -1000 && ch <= 4096);
    let clip = Rect {
        x: Fixed::from_bits(i32::from(cx)),
        y: Fixed::from_bits(i32::from(cy)),
        w: Fixed::from_bits(i32::from(cw)),
        h: Fixed::from_bits(i32::from(ch)),
    };

    // `None` leaves the logical clip completely unchanged.
    assert_eq!(constrain_physical_clip(clip, None), clip);

    let bx: u16 = kani::any();
    let by: u16 = kani::any();
    let bw: u16 = kani::any();
    let bh: u16 = kani::any();
    kani::assume(bx <= 4096 && by <= 4096 && bw <= 4096 && bh <= 4096);
    if let Some(boundary) = PhysicalRect::new(bx, by, bw, bh) {
        let out = constrain_physical_clip(clip, Some(boundary));
        let b_rect = Rect::new(
            boundary.x(),
            boundary.y(),
            boundary.width(),
            boundary.height(),
        );
        if out.w > Fixed::ZERO && out.h > Fixed::ZERO {
            // Non-empty result lies inside both `clip` and `boundary`.
            assert!(out.x >= clip.x && out.y >= clip.y);
            assert!(out.x + out.w <= clip.x + clip.w);
            assert!(out.y + out.h <= clip.y + clip.h);
            assert!(out.x >= b_rect.x && out.y >= b_rect.y);
            assert!(out.x + out.w <= b_rect.x + b_rect.w);
            assert!(out.y + out.h <= b_rect.y + b_rect.h);
        } else {
            assert_eq!(out, Rect::new(0, 0, 0, 0));
        }
    }
}
