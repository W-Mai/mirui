// `const CARD: StylePreset = style!(..)` (every template and example
// module) is rejected: `StylePreset` is not found (M0100) and `style!` is
// not supported (M0314, with the unrelated `rewrite with if, match..` help).
// Native: 1. The old pipeline accepted it.
// expect: 1
use mirui::prelude::*;

const CARD: StylePreset = style!(
    bg_color: ColorToken::SurfaceVariant,
    border_radius: 8,
);

fn probe() -> i32 {
    let _card = CARD;
    1
}
