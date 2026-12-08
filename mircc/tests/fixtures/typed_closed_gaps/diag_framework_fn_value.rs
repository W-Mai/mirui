// Using a non-concrete framework function (taking `impl Into<...>`) as a value
// is rejected with M0314 and an actionable closure-wrapper help.
// expect-errors: 1
// help-contains: wrap the call in a closure
use mirui::prelude::ThemeId;

pub fn probe() -> i32 {
    let f = ThemeId::from_owned;
    let _ = f;
    0
}
