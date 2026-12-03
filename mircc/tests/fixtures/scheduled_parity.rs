use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[component]
pub struct Spin {
    pub speed: Fixed,
}

#[model(export)]
pub struct Clock {
    #[observe]
    pub pulses: i32,
}

#[model]
impl Clock {
    pub fn new() -> Self {
        Self { pulses: 0 }
    }

    pub fn pulse(&mut self) {
        self.pulses += 1;
    }
}

#[system(order = Animation, export)]
pub fn spin(q: query!(mut Spin)) {
    for row in q {
        row.speed += Fixed::ONE;
    }
}

#[timer(every = 32, export)]
pub fn pulse(clock: model!(Clock)) {
    clock.pulse();
}

#[compose(export)]
pub fn panel(clock: model!(Clock)) -> Entity {
    ui! {
        Column () {
            View (id: "moving", width: 4, height: 4, bg_color: Color::rgb(255, 0, 0)) [
                Spin { speed: Fixed::ONE },
            ]
            Text (id: "readout", capacity: 32, ${ format_args!("P={}", clock.pulses()) })
        }
    }
}
