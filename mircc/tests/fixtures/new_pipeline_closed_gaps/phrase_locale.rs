// `tr!` builds a `Phrase` from literals as native code does; `pick` and
// `get` read its words, and locales are values with their variants.
// Native: 1 + 10 + 100 + 1000 + 10000 = 11111.
// expect: 11111
use mirui::core::i18n::{Locale, Phrase};

const LEVELS: Phrase = mirui::tr!(en: "Levels", zh: "选关");

fn probe() -> i32 {
    let zh = LEVELS.pick(Locale::ZhCn) == "选关";
    let en = Phrase::new("Back", "返回").pick(Locale::EnUs) == "Back";
    let current = LEVELS.get() == "Levels";
    let tag = Locale::from_tag("zh-CN") == Some(Locale::ZhCn);
    let words = LEVELS.en == "Levels" && LEVELS.zh == "选关";
    zh as i32 + 10 * en as i32 + 100 * current as i32 + 1000 * tag as i32 + 10000 * words as i32
}
