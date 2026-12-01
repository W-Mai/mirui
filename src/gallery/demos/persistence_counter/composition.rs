use crate::gallery::sample_style::{
    CENTERED_LABEL, CENTERED_SAMPLE, PRIMARY_ACTION, SECONDARY_ACTION, STEPPER_TRACK,
};
use crate::prelude::*;
use crate::ui::widgets::{Button, Text};

#[compose]
pub fn build_widgets(count: model!(Signal<i32>)) {
    //~focus-start
    ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 14
        ) {
            Text (
                text: ${ format_args!("Saved  {}", count.get()) },
                capacity: "Saved  ".len() + 11,
                style: CENTERED_LABEL,
                max_width: 260,
                height: 56,
                font_size: 26,
                text_color: ColorToken::OnSurface
            )
            Row (style: STEPPER_TRACK, max_width: 188) {
                Button (
                    "-",
                    style: SECONDARY_ACTION,
                    grow: 1
                ) on Tap { count.update(|n| *n -= 1); }
                Button (
                    "+",
                    style: PRIMARY_ACTION,
                    grow: 1
                ) on Tap { count.update(|n| *n += 1); }
            }
            Text (
                "Persists across reloads and restarts",
                style: CENTERED_LABEL,
                max_width: 280,
                height: 34,
                text_color: ColorToken::OnSurfaceVariant
            )
        }
    };
    //~focus-end
}
