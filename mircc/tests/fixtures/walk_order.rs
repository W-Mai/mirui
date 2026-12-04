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
            Column (height: 100) {
                if true {
                    Text ("static", height: 1)
                    walk $ 0..rows.count() with index by index {
                        View (width: 70 + index, height: 2)
                    }
                }
                walk 0..2 with group {
                    walk $ 0..rows.count() with index {
                        View (width: 80 + group * 10 + index, height: 2)
                    }
                    View (width: 100 + group, height: 2)
                }
            }
            Column (height: 100) {
                if $ rows.count() > 1 {
                    Column (height: 20) {
                        walk $ 0..rows.count() with index {
                            View (width: 110 + index, height: 2)
                        }
                        Text ("in branch", height: 1)
                    }
                } else {
                    View (width: 120, height: 2)
                }
                match $ rows.count() {
                    0 => {
                        View (width: 121, height: 2)
                    }
                    _ => {
                        Column (height: 20) {
                            walk $ 0..rows.count() with index {
                                View (width: 130 + index, height: 2)
                            }
                            Text ("in arm", height: 1)
                        }
                    }
                }
                walk $ 0..rows.count() with index {
                    View (width: 140 + index, height: 2)
                    if $ rows.count() > 2 {
                        View (width: 150 + index, height: 2)
                    }
                }
                Text ("after branches", height: 1)
            }
            Column (height: 100) {
                walk $ 0..rows.count() with group {
                    Column (width: 160 + group, height: 20) {
                        Text ("inner head", height: 1)
                        walk $ 0..rows.count() with index {
                            View (width: 170 + group * 10 + index, height: 2)
                        }
                        Text ("inner tail", height: 1)
                    }
                }
                Text ("after nested", height: 1)
            }
        }
    }
}
