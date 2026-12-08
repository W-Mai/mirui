// `Theme::with_many` takes an array or a `Vec` of pairs, which cross as a
// slice the native side collects. Native: 3 + 6 + 9 + 1 = 19.
// expect: 19
use mirui::prelude::*;
use mirui::ui::theme::{ColorToken, Theme};

fn probe() -> i32 {
    let t = Theme::dark().with_many([
        (ColorToken::Primary, Color::rgb(1, 2, 3)),
        (ColorToken::Surface, Color::rgb(4, 5, 6)),
    ]);
    let pairs = vec![(ColorToken::Outline, Color::rgb(7, 8, 9))];
    let t = t.with_many(pairs);
    let same = Theme::dark().with_many(Vec::new()).resolve(ColorToken::Primary)
        == Theme::dark().resolve(ColorToken::Primary);
    t.resolve(ColorToken::Primary).b as i32
        + t.resolve(ColorToken::Surface).b as i32
        + t.resolve(ColorToken::Outline).b as i32
        + same as i32
}
