use mirui::anim::{Motion, Spring, Tween};
use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::prelude::*;

#[component]
pub struct Seed(pub i32);

#[component]
pub struct Started;

#[component]
pub struct Pulse(pub Motion);

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Row {
            View (id: "tween", width: 2, height: 6) [Seed(0)]
            View (id: "spring", width: 2, height: 6) [Seed(1)]
        }
    }
}

#[system(export)]
pub fn start(rows: query!(Entity, Seed; without Started;), c: commands!()) {
    for (e, seed) in rows {
        let motion: Motion = if seed.0 == 0 {
            Tween::ease_to(Fixed::from_int(2), Fixed::from_int(20), 80).into()
        } else {
            Spring::new(Fixed::from_int(2), Fixed::from_int(30), 200, Fixed::ZERO).into()
        };
        c.insert(e, Pulse(motion));
        c.insert(e, Started);
    }
}

#[system(order = Animation, export)]
pub fn pulse(
    delta: res!(optional DeltaTimeMs),
    rows: query!(Entity, mut Pulse, mut Style),
    c: commands!(),
) {
    let ms = match delta {
        Some(delta) => delta.0,
        None => 16,
    };
    for (e, mut pulse, mut style) in rows {
        let mut motion = pulse.0;
        let frame = mirui::__macro_support::step_motion(&mut motion, ms);
        pulse.0 = motion;
        style.layout.width = Dimension::Px(frame.value);
        if frame.done {
            c.remove::<Pulse>(e);
        }
    }
}
