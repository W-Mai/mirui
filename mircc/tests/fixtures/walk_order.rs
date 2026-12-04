use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[model(export)]
pub struct Rows {
    #[observe]
    pub count: i32,
}

#[model]
impl Rows {
    pub fn new() -> Self {
        Self { count: 2 }
    }

    pub fn resize(&mut self, count: i32) {
        self.count = count;
    }
}

#[compose(export)]
pub fn panel(rows: model!(Rows)) -> Entity {
    ui! {
        Column () {
            Column (height: 100) {
                Text ("head", height: 1)
                walk $ 0..rows.count() with index {
                    View (width: 10 + index, height: 2)
                }
                Text ("tail", height: 1)
            }
            Column (height: 100) {
                walk $ 0..rows.count() with index {
                    View (width: 20 + index, height: 2)
                }
                walk $ 0..rows.count() with index {
                    View (width: 30 + index, height: 2)
                }
                if $ rows.count() > 1 {
                    Text ("many", height: 1)
                }
                Text ("end", height: 1)
            }
            Column (height: 100) {
                walk $ 0..(rows.count() - 2) with index {
                    View (width: 40 + index, height: 2)
                }
                Text ("after empty", height: 1)
            }
            Column (height: 100) {
                walk $ 0..rows.count() with index {
                    View (width: 50 + index, height: 2)
                    View (width: 60 + index, height: 2)
                }
                Text ("after pairs", height: 1)
            }
        }
    }
}
