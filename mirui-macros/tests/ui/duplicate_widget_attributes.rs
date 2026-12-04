use mirui::prelude::*;
use mirui::ui::widgets::{Button, ParagraphStyle, Text, TextInput};

#[compose]
fn panel() -> mirui::ecs::Entity {
    let lines = Signal::new(2u8);
    ui! {
        Column () {
            View (id: "first", id: "second")
            Text ("a", paragraph: ParagraphStyle::new(), paragraph: ParagraphStyle::label())
            Button ("a", paragraph: ParagraphStyle::new(), paragraph: ParagraphStyle::label())
            TextInput (lines: ${ lines.get() })
        }
    }
}

fn main() {}
