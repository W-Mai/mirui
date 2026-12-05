// A native enum with payload variants (`ThemedColor`) is built, matched and
// stored in a native handle's field; fieldless native enums compare with
// `==`. Native: matched token 1, read back through the field 10, enum
// equality 100.
// expect: 111
use mirui::prelude::*;
use mirui::ui::style::StyleFields;
use mirui::ui::theme::{ThemedColor, WidgetState};

fn probe() -> i32 {
    let c = ThemedColor::Token(ColorToken::Secondary);
    let mut n = match c {
        ThemedColor::Token(ColorToken::Secondary) => 1,
        _ => 0,
    };
    let mut f = StyleFields::EMPTY;
    f.bg_color = Some(Some(c));
    if let Some(Some(ThemedColor::Token(ColorToken::Secondary))) = f.bg_color {
        n += 10;
    }
    if WidgetState::Hovered == WidgetState::Hovered && WidgetState::Hovered != WidgetState::Pressed {
        n += 100;
    }
    if let Some(Some(ThemedColor::Raw(_))) = f.bg_color {
        n += 1000;
    }
    n
}
