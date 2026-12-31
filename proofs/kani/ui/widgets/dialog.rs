use super::*;

#[kani::proof]
fn clamp_panel_position_never_panics_and_stays_in_viewport() {
    let vx: i16 = kani::any();
    let vy: i16 = kani::any();
    let vw: u16 = kani::any();
    let vh: u16 = kani::any();
    let x: i16 = kani::any();
    let y: i16 = kani::any();
    let pw: u16 = kani::any();
    let ph: u16 = kani::any();

    kani::assume(vw <= 4096 && vh <= 4096 && pw <= 4096 && ph <= 4096);
    kani::assume((-4096..=4096).contains(&vx) && (-4096..=4096).contains(&vy));
    kani::assume((-8192..=8192).contains(&x) && (-8192..=8192).contains(&y));

    let vp = Rect::new(
        Fixed::from_int(i32::from(vx)),
        Fixed::from_int(i32::from(vy)),
        Fixed::from_int(i32::from(vw)),
        Fixed::from_int(i32::from(vh)),
    );
    let out = clamp_panel_position(
        Fixed::from_int(i32::from(x)),
        Fixed::from_int(i32::from(y)),
        Fixed::from_int(i32::from(pw)),
        Fixed::from_int(i32::from(ph)),
        vp,
    );
    assert!(out.x >= vp.x);
    assert!(out.y >= vp.y);
    if pw <= vw {
        assert!(out.x + Fixed::from_int(i32::from(pw)) <= vp.x + vp.w);
    }
    if ph <= vh {
        assert!(out.y + Fixed::from_int(i32::from(ph)) <= vp.y + vp.h);
    }
}

#[kani::proof]
fn dialog_card_dimensions_stay_bounded_and_non_negative() {
    let vw: u16 = kani::any();
    let vh: u16 = kani::any();
    let cw: u16 = kani::any();
    let ch: u16 = kani::any();
    kani::assume((160..=4096).contains(&vw) && (160..=4096).contains(&vh));
    kani::assume((120..=2048).contains(&cw) && ch <= 2048);

    let spec = DialogCardSpec {
        card_width: Fixed::from_int(i32::from(cw)),
        card_padding: Fixed::from_int(14),
        header_height: Fixed::from_int(36),
        show_close_button: true,
    };
    let vp = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(i32::from(vw)),
        Fixed::from_int(i32::from(vh)),
    );
    let (card, close) = compute_dialog_card(spec, vp, Fixed::from_int(i32::from(ch)));
    assert!(card.w > Fixed::ZERO && card.h > Fixed::ZERO);
    assert!(card.x >= vp.x && card.y >= vp.y);
    assert!(close.w > Fixed::ZERO && close.h > Fixed::ZERO);
}
