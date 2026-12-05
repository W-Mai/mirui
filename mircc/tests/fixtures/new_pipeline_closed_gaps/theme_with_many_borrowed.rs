// A reference to the pairs iterates `&(ColorToken, Color)`, not the
// pairs `with_many` takes, so natively it is rejected.
// expect-errors: 1
use mirui::prelude::*;
use mirui::ui::theme::{ColorToken, Theme};

fn probe() -> i32 {
    let borrowed = [(ColorToken::Primary, Color::rgb(1, 2, 3))];
    let u = Theme::dark().with_many(&borrowed);
    u.resolve(ColorToken::Primary).b as i32
}
