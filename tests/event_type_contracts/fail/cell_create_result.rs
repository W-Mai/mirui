use mirui::prelude::*;

#[compose]
fn panel() {
    ui! {
        LazyList () on CreateCell(|_| true)
    };
}

fn main() {}
