use mirui::prelude::*;

#[component]
#[derive(Default)]
pub struct Meter {
    pub internal: i32,
}

#[component]
pub struct Bad {
    #[property]
    pub width: i32,
}

#[compose]
fn panel() {
    ui! { Meter(internal: 3) };
}

fn main() {}
