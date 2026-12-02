use mirui::prelude::*;

#[component]
#[derive(Default)]
struct CustomFlag {
    #[property]
    flag: bool,
}

#[compose]
fn screen() {
    ui! {
        CustomFlag (flag: ${ true }, animate: (flag = SNAPPY))
    };
}

fn main() {}
