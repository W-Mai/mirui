// A `model!(owned T)` field (design 6.5, "existing") is rejected with
// M0202 `type macro model! is not supported here`, and `Pt::new().into()`
// with M0205. Native (as plain structs): 2. Accepted by the old pipeline.
// expect: 2
use mirui::prelude::*;

#[model]
pub struct Pt {
    pub x: i32,
}

#[model]
impl Pt {
    pub fn new() -> Self {
        Self { x: 0 }
    }
    pub fn shift(&mut self, dx: i32) {
        self.x += dx;
    }
}

#[model(export)]
pub struct P {
    #[observe]
    pub v: i32,
    pub pos: model!(owned Pt),
}

#[model]
impl P {
    pub fn new() -> Self {
        Self { v: 0, pos: Pt::new().into() }
    }
    pub fn run(&mut self) {
        self.pos.shift(1);
        self.v = self.pos.x();
    }
}

fn probe() -> i32 {
    let mut p = P::new();
    p.run();
    p.run();
    p.v
}
