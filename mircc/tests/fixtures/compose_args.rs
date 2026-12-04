use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[model(export)]
pub struct Gauge {
    #[observe]
    pub level: i32,
}

#[model]
impl Gauge {
    pub fn new() -> Self {
        Self { level: 3 }
    }

    pub fn raise(&mut self, level: i32) {
        self.level = level;
    }
}

#[compose]
fn bar(width: prop!(i32), height: i32) -> Entity {
    ui! {
        Column (height: 20) {
            View (width: ${ width }, height: height)
            View (width: ${ width.get() + 1 }, height: 1)
            if $ width.get() > 5 {
                Text ("high", height: 1)
            }
        }
    }
}

#[compose]
fn forward(width: prop!(i32)) -> Entity {
    ui! {
        Column (height: 40) {
            bar (width, 2)
            bar ($ width, 3)
            bar (${ width.get() * 2 }, 4)
        }
    }
}

#[compose(export)]
pub fn panel(gauge: model!(Gauge)) -> Entity {
    ui! {
        Column (height: 300) {
            bar (4, 5)
            bar (gauge.level(), 6)
            bar ($ gauge.level(), 7)
            bar (${ gauge.level() + 10 }, 8)
            forward (9)
            forward ($ gauge.level())
            walk 0..2 with index {
                bar ($ gauge.level() + index, 2)
            }
        }
    }
}
