// `const CARD: StylePreset = style!(..)` (every template and example
// module) and `style!` with transitions and presence poses in an
// expression: the dynamic form of the shared expansion builds the preset
// with `from_common`, `with_transition` per slot, `with_enter` and
// `with_exit`. Native: 1.
// expect: 1
use mirui::prelude::*;

const CARD: StylePreset = style!(
    bg_color: ColorToken::SurfaceVariant,
    border_radius: 8,
);

fn probe() -> i32 {
    let _card = CARD;
    let _motion = style!(
        border_radius: 9,
        width: 40,
        gap: 4,
        animate: (border_radius = SNAPPY, width = SMOOTH),
        enter: Presence::new(SNAPPY).fade(),
        exit: Presence::new(SMOOTH).fade(),
    );
    1
}
