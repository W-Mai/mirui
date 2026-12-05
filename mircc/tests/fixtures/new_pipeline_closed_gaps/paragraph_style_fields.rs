// `ParagraphStyle` fields are read and written by name, and a struct
// literal fills the rest from its base. Native: 11111.
// expect: 11111
use mirui::prelude::*;
use mirui::ui::widgets::{ParagraphStyle, TextAlign, TextVerticalAlign, TextWrap};

fn label(align: TextAlign) -> ParagraphStyle {
    ParagraphStyle {
        wrap: TextWrap::NoWrap,
        align,
        vertical_align: TextVerticalAlign::Center,
        max_lines: Some(1),
        ..ParagraphStyle::default()
    }
}

fn probe() -> i32 {
    let s = label(TextAlign::End);
    let mut t = ParagraphStyle { max_lines: None, ..s.clone() };
    t.align = TextAlign::Start;
    (s.wrap == TextWrap::NoWrap) as i32
        + (s.align == TextAlign::End && t.align == TextAlign::Start) as i32 * 10
        + s.max_lines.unwrap_or(0) as i32 * 100
        + t.max_lines.is_none() as i32 * 1000
        + (t.vertical_align == TextVerticalAlign::Center && t != s) as i32 * 10000
}
