// `ThemeInfo::new` takes literals as native code writes them, and the info
// names the palette `with_info` builds. Native: 1 + 10 + 100 = 111.
// expect: 111
use mirui::prelude::*;
use mirui::ui::theme::{ColorToken, Theme, ThemeInfo};

fn probe() -> i32 {
    let info = ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette");
    let same = info == ThemeInfo::from_owned("ocean", "Ocean", "Low-glare cyan palette");
    let other = info == ThemeInfo::new("sea", "Ocean", "Low-glare cyan palette");
    let theme = Theme::dark().with_info(info);
    let kept = theme.resolve(ColorToken::Primary) == Theme::dark().resolve(ColorToken::Primary);
    same as i32 + 10 * (!other) as i32 + 100 * kept as i32
}
