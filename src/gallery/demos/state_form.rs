extern crate alloc;

use crate::core::reactive::{Computed, Signal};
use crate::gallery::sample_style::{CENTERED_SAMPLE, PRIMARY_ACTION};
use crate::prelude::*;
use crate::ui::widgets::{Placeholder, TextEditing};

const FORM_WIDTH: StylePreset = style!(width: Dimension::FULL, max_width: 280);
const SUBMIT_STYLE: StylePreset =
    style!(frame: (Dimension::FULL, 44), max_width: 280, font_size: 16, border_radius: 22);

#[compose]
pub fn build_widgets() {
    let name_filled = Signal::new(false);
    let agreed = Signal::new(false);
    let can_submit = {
        let (name_filled, agreed) = (name_filled.clone(), agreed.clone());
        Computed::new(move || name_filled.get() && agreed.get())
    };

    let name_changed = name_filled.clone();
    let agreement_changed = agreed.clone();
    let submit_bg = can_submit.clone();

    //~focus-start
    ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 12
        ) {
            Text (
                "Signal form",
                style: FORM_WIDTH,
                height: 34,
                font_size: 20,
                text_color: ColorToken::OnSurface
            )
            TextInput (
                id: "state_form_name",
                style: FORM_WIDTH,
                height: 42,
                font_size: 15,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 22
            ) [
                Placeholder::new("Your name"),
            ] on TextEditing::Changed { name_changed.set(event.len > 0); }
            Row (
                style: FORM_WIDTH,
                height: 38,
                align: AlignItems::Center,
                gap: 10
            ) {
                Checkbox (
                    frame: 24,
                    border_radius: 8,
                    unchecked_color: ColorToken::Outline
                ) on Toggled { agreement_changed.set(event.now); }
                Text (
                    "I agree to continue",
                    grow: 1,
                    font_size: 14,
                    text_color: ColorToken::OnSurface
                )
            }
            if $submit_bg {
                Button (
                    "Ready to submit",
                    id: "state_form_submit_ready",
                    style: PRIMARY_ACTION,
                    width: Dimension::FULL,
                    max_width: 280,
                    font_size: 16
                )
            } else {
                Button (
                    "Complete the form",
                    id: "state_form_submit_pending",
                    style: SUBMIT_STYLE,
                    normal_color: ColorToken::Outline,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
        }
    };
    //~focus-end
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install_sample(app);
    app.compose(parent, build_widgets());
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(360, 280);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/state_form.rs"]
mod tests;
