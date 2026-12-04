use mirui::prelude::*;
use mirui::ui::layout::Padding;

const SIZE: Fixed = Fixed::from_int(6);

#[compose]
fn boxed(pad: i32, size: Fixed) -> Entity {
    ui! {
        Column (height: 60) {
            View (padding: Padding::all(pad), width: Fixed::from_int(pad), height: pad.max(2)) {
                View (width: 3, height: 3)
            }
            View (padding: Padding::hv(pad, 2), width: Dimension::px(pad), height: 4) {
                View (width: 3, height: 3)
            }
            View (padding: (pad, pad), border_radius: Fixed::from_int(pad * 2), height: 9)
            View (padding: Padding::all(pad + 1), height: 9) {
                View (width: 3, height: 3)
            }
            View (padding: Padding::hv(size, size), width: size, border_radius: size, height: 7)
            View (padding: (size, size), width: size.max(Fixed::ONE), height: 7)
        }
    }
}

#[compose(export)]
pub fn panel(level: i32) -> Entity {
    let base = Fixed::from_int(level);
    ui! {
        Column (height: 300) {
            boxed (level, base)
            boxed (5, SIZE)
        }
    }
}
