use mirui::__macro_support::NodeContext;
use mirui::input::event::input::Rotary;
use mirui::input::event::lifecycle::Started;

#[mirui::event]
fn rotary(input: event!(Rotary)) {
    let _ = input;
}

#[mirui::event]
fn started(input: event!(Started)) {
    let _ = input;
}

fn main() {
    let _ = rotary::callback::<NodeContext>();
    let _ = started::callback::<NodeContext>();
}
