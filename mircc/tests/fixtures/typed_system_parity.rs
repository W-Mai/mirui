use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::prelude::*;

#[component]
pub struct Spin {
    pub turns: i32,
    pub rate: Fixed,
    pub active: bool,
}

#[component]
pub struct Speed(pub i32);

#[component]
pub struct Mark;

#[component]
pub struct Age(pub u32);

#[model(export)]
pub struct Tally {
    #[observe]
    pub total: i32,
    #[observe]
    pub calls: u32,
}

#[model]
impl Tally {
    pub fn new() -> Self {
        Self { total: 0, calls: 0 }
    }

    pub fn add(&mut self, amount: i32) {
        self.total += amount;
        self.calls += 1;
    }

    pub fn high(&self) -> bool {
        self.total > 40
    }
}

#[system(export)]
pub fn step(q: query!(Entity, mut Spin, Speed; without Mark;)) {
    for (_entity, mut spin, speed) in q {
        spin.turns += speed.0;
        spin.rate += Fixed::ONE;
        if spin.turns > 12 {
            spin.active = false;
        }
    }
}

#[system(export)]
pub fn feed(tally: model!(Tally), q: query!(mut Spin)) {
    if tally.calls() > 4 {
        return;
    }
    for mut spin in q {
        if spin.active {
            tally.add(spin.turns + 3);
        }
        if tally.high() {
            spin.rate = Fixed::from_int(tally.total());
            return;
        }
    }
}

#[system(export)]
pub fn mark(spins: query!(mut Spin; with Speed;)) {
    'rows: for mut spin in spins {
        for _ in 0..2 {
            if spin.turns > 30 {
                continue 'rows;
            }
            spin.turns += 1;
            if spin.turns % 3 == 0 {
                break 'rows;
            }
        }
    }
}

#[system(export)]
pub fn age(delta: res!(DeltaTimeMs), q: query!(Entity, mut Age), commands: commands!()) {
    for (entity, mut age) in q {
        age.0 += delta.0 as u32;
        if age.0 > 40 {
            commands.despawn(entity);
        }
    }
}

#[system(export)]
pub fn tag(q: query!(Entity, Spin; without Mark;), commands: commands!()) {
    for (entity, spin) in q {
        if spin.turns > 15 {
            commands.insert(entity, Mark);
            commands.insert(entity, Age(spin.turns as u32));
        }
        if !spin.active {
            commands.remove::<Speed>(entity);
        }
    }
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Column () {
            View (id: "a") [
                Speed(2),
                Spin { turns: 0, rate: Fixed::ONE, active: true },
            ]
            View (id: "b") [
                Speed(5),
                Spin { turns: 10, rate: Fixed::from_int(3), active: false },
                Mark,
            ]
            View (id: "c") [
                Spin { turns: 7, rate: Fixed::ZERO, active: true },
                Age(3),
            ]
        }
    }
}
