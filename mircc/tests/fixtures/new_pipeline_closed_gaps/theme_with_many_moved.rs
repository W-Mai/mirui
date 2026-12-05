// The pairs move into `with_many`, as natively; using them again is an
// error.
// expect-errors: 1
use mirui::prelude::*;
use mirui::ui::theme::{ColorToken, Theme};

fn probe() -> i32 {
    let pairs = vec![(ColorToken::Outline, Color::rgb(7, 8, 9))];
    let t = Theme::dark().with_many(pairs);
    let again = t.with_many(pairs);
    again.resolve(ColorToken::Outline).b as i32
}
