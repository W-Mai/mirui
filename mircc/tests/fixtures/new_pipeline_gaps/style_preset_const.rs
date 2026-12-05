// `const CARD: StylePreset = style!(..)` (every template and example
// module) is rejected: the const stays with the role lowering, so typed
// code cannot use it (M0314). `style!` in typed code expands to the native
// tokens but stops at `StylePreset::from_common_parts`, which the API
// catalog does not describe yet (M0106).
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
