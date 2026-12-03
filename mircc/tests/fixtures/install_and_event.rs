use mirui::ecs::DeltaTimeMs;
use mirui::input::event::gesture::Tap;
use mirui::prelude::*;
use mirui::ui::widgets::Slider;

#[model(export)]
pub struct Counter {
    #[observe]
    pub value: i32,
}

#[model]
impl Counter {
    pub fn new() -> Self {
        Self { value: 0 }
    }

    pub fn add(&mut self, amount: i32) {
        self.value += amount;
    }
}

#[component]
pub struct Mark;

#[event]
fn tapped(
    counter: model!(Counter),
    step: i32,
    divisor: i32,
    payload: event!(Tap),
    target: entity!(),
    marks: query!(Entity, Mark),
    dt: res!(DeltaTimeMs),
    commands: commands!(),
) {
    if payload.x > Fixed::ZERO && payload.target == target {
        for (entity, _) in marks {
            if entity == target {
                commands.remove::<Mark>(target);
                counter.add(step / divisor + dt.0 as i32);
            }
        }
    }
}

#[compose(export)]
pub fn panel(counter: model!(Counter), step: i32, divisor: i32) -> Entity {
    ui! {
        View (id: "tap", width: 16, height: 16) [
            Mark,
        ] on Tap(tapped::callback(counter.clone(), step + counter.value(), divisor))
    }
}

#[system]
fn add_frame(counter: model!(Counter)) {
    counter.add(4);
}

#[timer(every = 16)]
fn add_period(counter: model!(Counter)) {
    counter.add(11);
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>, counter: model!(Counter), amount: i32) {
    if amount > 0 {
        app.add_system(add_frame::system(counter.clone()));
    }
    app.add_timer(add_period::timer(counter.clone()));
}

#[mirui::event]
fn slider_changed(counter: model!(Counter), evt: event!(mirui::ui::widgets::slider::ValueChanged)) {
    if evt.new > evt.old {
        counter.add(5);
    }
}

#[event]
fn hover_changed(
    evt: event!(mirui::input::event::hover::HoverChanged),
    target: entity!(),
    commands: commands!(),
) {
    if evt.hovered && evt.x > Fixed::ZERO {
        commands.remove::<Mark>(target);
    }
}

#[compose(export)]
pub fn notifications(counter: model!(Counter)) -> Entity {
    ui! {
        Slider (id: "tap") [
            Mark,
        ] on ValueChanged(slider_changed::callback(counter.clone())) on HoverChanged(hover_changed::callback())
    }
}
