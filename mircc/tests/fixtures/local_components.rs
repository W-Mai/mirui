use mirui::ecs::Entity;
use mirui::prelude::*;

#[component]
pub struct Tag;

#[component]
pub struct Speed(pub Fixed);

#[component]
pub struct Spin {
    pub speed: Fixed,
    pub active: bool,
}

#[component]
pub struct Big {
    pub a: i32,
    pub b: i32,
    pub c: i32,
    pub d: i32,
    pub e: i32,
    pub f: Fixed,
}

#[model(export)]
pub struct Settings {
    #[observe]
    pub count: i32,
}

#[model]
impl Settings {
    pub fn new() -> Self {
        Self { count: 4 }
    }
}

#[compose(export)]
pub fn panel(settings: model!(Settings), amount: prop!(i32)) -> Entity {
    ui! {
        Column (id: "parent") [
            Tag,
        ] {
            View (id: "child") [
                Speed(Fixed::from_int(3)),
                Spin {
                    speed: Fixed::from_int(amount.get() + settings.count()),
                    active: true,
                },
                Big {
                    a: 1,
                    b: 2,
                    c: 3,
                    d: 4,
                    e: amount.get() + 1,
                    f: Fixed::from_int(amount.get()),
                },
            ]
            View (id: "defaults") [
                Spin {
                    speed: Fixed::ZERO,
                    active: false,
                },
            ]
        }
    }
}
