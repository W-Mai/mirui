use super::model::CounterModel;
use crate::gallery::sample_style::{
    CENTERED_LABEL, CENTERED_SAMPLE, PRIMARY_ACTION, SECONDARY_ACTION, STEPPER_TRACK,
};
use crate::prelude::*;
use crate::ui::widgets::{Button, Text};

#[compose]
pub fn build_widgets(counter: model!(CounterModel)) {
    //~focus-start
    ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 6,
            font_size: 12,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Count",
                style: CENTERED_LABEL,
                height: 16,
                text_color: ColorToken::OnSurfaceVariant
            )
            Text (
                style: CENTERED_LABEL,
                text: ${ format_args!("{}", counter.count()) },
                capacity: 11,
                height: 76,
                font_size: 48
            )
            Row (style: STEPPER_TRACK, max_width: 208) {
                Button (
                    "-",
                    style: SECONDARY_ACTION,
                    grow: 1
                ) on Tap { counter.decrement(); }
                Button (
                    "+",
                    style: PRIMARY_ACTION,
                    grow: 1
                ) on Tap { counter.increment(); }
            }
        }
    };
    //~focus-end
}
