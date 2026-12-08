// A method returning `std::vec::Drain` hands its caller the drained
// elements, which a `for` loop or a chain consumes; the vector is left
// empty. Native: 2 * 100 + 1 * 10 + 1 = 211.
// expect: 211
use mirui::prelude::*;

struct Sim {
    events: Vec<i32>,
}

impl Sim {
    fn drain_events(&mut self) -> std::vec::Drain<'_, i32> {
        self.events.drain(..)
    }
}

struct Model {
    sim: Sim,
}

fn probe() -> i32 {
    let mut m = Model { sim: Sim { events: vec![3, 4] } };
    let mut seen = 0;
    for e in m.sim.drain_events() {
        seen += e - e + 1;
    }
    m.sim.events.push(9);
    let rest = m.sim.drain_events().count() as i32;
    seen * 100 + rest * 10 + (m.sim.events.is_empty() as i32)
}
