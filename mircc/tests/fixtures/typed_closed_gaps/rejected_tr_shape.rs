// `tr!` takes the English and then the Chinese words, as its native rules.
// expect-errors: 1
// help-contains: expected `zh:`
use mirui::tr;

fn probe() -> i32 {
    let _ = tr!(en: "Go", cn: "返回");
    0
}
