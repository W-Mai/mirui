use mirui::anim::{SNAPPY, Tween};
use mirui::app::Setup;
use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::input::event::gesture::Tap;
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};
use mirui::ui::{ComputedRect, Hidden};

#[component]
pub struct Mark;

#[component]
pub struct Speed(pub Fixed);

#[model(export)]
pub struct Board {
    #[observe]
    pub ticks: i32,
    #[observe]
    pub flag: bool,
}

#[model]
impl Board {
    pub fn new() -> Self {
        Self {
            ticks: 0,
            flag: false,
        }
    }

    pub fn tick(&mut self, amount: i32) {
        self.ticks += amount;
    }

    pub fn toggle(&mut self) {
        self.flag = !self.flag;
    }
}

#[system(order = Animation, export, name = "board::movers", expect = [Speed, Mark])]
pub fn movers(
    board: model!(Board),
    dt: res!(DeltaTimeMs),
    rows: query!(Entity, mut Speed, optional Mark; with Style; without Hidden;),
    rects: query!(ComputedRect; with Mark;),
    commands: commands!(),
) {
    for (entity, mut speed, mark) in rows {
        speed.0 += Fixed::from_int(dt.0 as i32);
        if mark.is_none() {
            commands.insert(entity, Mark);
        }
    }
    for rect in rects {
        if rect.0.w > Fixed::ZERO {
            board.tick(1);
        }
    }
}

#[system(expect = Mark)]
pub fn single_expect() {}

#[timer(after = 16, export)]
pub fn once(board: model!(Board)) {
    board.tick(1);
}

#[timer(every = 32, export)]
pub fn periodic(board: model!(Board), entity: entity!(), commands: commands!()) {
    board.tick(1);
    commands.insert(entity, Mark);
}

#[timer(repeat = (3, 16), export)]
pub fn repeated(board: model!(Board)) {
    board.tick(1);
}

#[timer(until = (1000, 16), export)]
pub fn bounded(board: model!(Board)) {
    board.tick(1);
}

#[animate(component = Grow, export)]
pub fn apply_grow(
    value: motion!(),
    style: component!(mut Style),
    mark: component!(Mark),
    entity: entity!(),
    board: model!(Board),
    commands: commands!(),
) {
    style.layout.width = Dimension::Px(value);
    if board.flag() {
        commands.insert(entity, Mark);
    }
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>, board: model!(Board), enabled: bool) {
    if enabled {
        app.add_system(movers::system(board.clone()));
        app.add_timer(once::timer(board.clone()));
    }
}

#[event]
fn tapped(
    board: model!(Board),
    step: i32,
    input: event!(Tap),
    target: entity!(),
    marks: query!(Entity; with Mark;),
    dt: res!(DeltaTimeMs),
    commands: commands!(),
) {
    if matches!(step, 1 | 2 if input.target == target) {
        for entity in marks {
            commands.remove::<Mark>(entity);
        }
        board.tick(step + dt.0 as i32);
        board.toggle();
    }
}

#[compose]
fn readout(value: prop!(i32), anchor: Entity) -> Entity {
    let width = if let Some(speed) = com!(anchor, Speed) {
        speed.0
    } else {
        Fixed::ONE
    };
    ui! {
        View (id: "readout", width: ${ Dimension::Px(width) }, height: ${ value })
    }
}

#[compose(export)]
pub fn panel(board: model!(Board)) -> Entity {
    let smooth = animated!(SNAPPY, board.ticks());
    ui! {
        Column (gap: 2) {
            Text (id: "label", capacity: 32, ${ format_args!("T={}", smooth.get()) })
            Button (id: "tap", text: "tap") [
                Mark,
                Speed(Fixed::ONE),
            ] on Tap(tapped::callback(board.clone(), 1))
            if ${ board.flag() } {
                View (width: 4, height: 4)
            } else {
                View (width: 8, height: 4)
            }
            match ${ board.ticks() } {
                0 => { View (width: 2, height: 2) }
                _ => { View (width: 3, height: 2) }
            }
            walk 0..3 with index {
                View (width: 2, height: index)
            }
            View (id: "grow", width: 2, height: 2) [
                Mark,
                Grow(Tween::ease_to(Fixed::ONE, Fixed::from_int(8), 80).into()),
            ]
        }
    }
}
