use mirui::prelude::*;
use mirui::ui::widgets::{Button, ParagraphStyle, Text};

#[compose]
fn panel() -> mirui::ecs::Entity {
    ui! {
        Column () {
            View (id: "first", id: "second")
            Text ("a", paragraph: ParagraphStyle::new(), paragraph: ParagraphStyle::label())
            Button ("a", paragraph: ParagraphStyle::new(), paragraph: ParagraphStyle::label())
        }
    }
}

fn main() {}
