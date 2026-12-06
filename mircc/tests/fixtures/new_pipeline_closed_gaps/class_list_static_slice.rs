// A `ClassList` from a borrowed array of string literals, which the
// compiler promotes to a slice constant, equals the native one; a list with
// other names does not.
// Native: 1 + 10 = 11.
// expect: 11
use mirui::ui::ClassList;

fn probe() -> i32 {
    let card: &'static [&'static str] = &["card", "raised"];
    let again: &'static [&'static str] = &["card", "raised"];
    let short: &'static [&'static str] = &["card"];
    let names = ClassList::from(card);
    let same = names.eq(&ClassList::from(again));
    let other = !names.eq(&ClassList::from(short));
    same as i32 + 10 * other as i32
}
