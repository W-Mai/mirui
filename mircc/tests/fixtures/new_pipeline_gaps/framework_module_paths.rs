// Framework items imported by their module path (as the templates and
// examples do) are unresolved (M0101): `mirui::anim::SNAPPY`,
// `mirui::app::Setup`, `mirui::ui::widgets::{Button, Text}`. Only prelude
// names resolve. Native: 1. The old pipeline accepted these modules.
// expect: 1
use mirui::anim::{SNAPPY, Tween};
use mirui::app::Setup;
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

fn probe() -> i32 {
    let _ = SNAPPY;
    1
}
