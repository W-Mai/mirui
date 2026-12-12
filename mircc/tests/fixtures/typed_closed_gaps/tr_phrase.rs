// `tr!` builds a `Phrase` as its native definition does; without an `I18n`
// resource the locale is English. Native: 6 * 10 + 6 = 66.
// expect: 66
use mirui::core::i18n::{Locale, Phrase};
use mirui::tr;

const LEVELS: Phrase = tr!(en: "Levels", zh: "选关");

fn probe() -> i32 {
    let back = mirui::tr!(en: "Go", zh: "返回",);
    LEVELS.get().len() as i32 * 10 + back.pick(Locale::ZhCn).len() as i32
}
