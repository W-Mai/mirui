use mirui::anim::{Motion, Tween};
use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::prelude::*;
use mirui::ui::IgnoreHitTest;

#[component]
pub struct Seed(pub i32);

#[component]
pub struct Marked;

#[component]
pub struct Span {
    pub from: i32,
    pub to: i32,
}

#[component]
pub struct Pulse(pub Motion);

fn pulse(to: i32) -> Pulse {
    Pulse(Tween::ease_to(Fixed::from_int(2), Fixed::from_int(to), 60).into())
}

#[compose(export)]
pub fn panel(k: i32) -> Entity {
    ui! {
        Row {
            View (height: 6) [Seed(k + 1), Marked]
            View (height: 6) [Span { from: k, to: k * 3 + 4 }, IgnoreHitTest]
            View (height: 6) [pulse(k + 20), Seed(7)]
        }
    }
}

#[system(export)]
pub fn seeded(rows: query!(Seed, mut Style)) {
    for (seed, mut style) in rows {
        style.layout.width = Dimension::Px(Fixed::from_int(seed.0));
    }
}

#[system(export)]
pub fn marked(rows: query!(Marked, mut Style)) {
    for (_, mut style) in rows {
        style.layout.min_width = Dimension::Px(Fixed::from_int(11));
    }
}

#[system(export)]
pub fn spanned(rows: query!(Span, mut Style)) {
    for (span, mut style) in rows {
        style.layout.width = Dimension::Px(Fixed::from_int(span.to - span.from));
    }
}

#[system(order = Animation, export)]
pub fn step(delta: res!(DeltaTimeMs), rows: query!(Entity, mut Pulse, mut Style), c: commands!()) {
    let ms = delta.0;
    for (e, mut pulse, mut style) in rows {
        let mut motion = pulse.0;
        let frame = mirui::__macro_support::step_motion(&mut motion, ms);
        pulse.0 = motion;
        style.layout.height = Dimension::Px(frame.value);
        if frame.done {
            c.remove::<Pulse>(e);
        }
    }
}
