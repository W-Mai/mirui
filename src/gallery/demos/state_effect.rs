extern crate alloc;

use crate::core::reactive::{Signal, effect_with_widget};
use crate::gallery::sample_style::{CENTERED_LABEL, CENTERED_SAMPLE, PRIMARY_ACTION};
use crate::prelude::*;

#[compose]
pub fn build_widgets() {
    let value = Signal::new(0i32);
    let changes = Signal::new(0i32);
    let (bump, vlabel, clabel) = (value.clone(), value.clone(), changes.clone());

    //~focus-start
    let panel = ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 10
        ) {
            Text (
                style: CENTERED_LABEL,
                max_width: 260,
                text: ${ format_args!("Value  {}", vlabel.get()) },
                capacity: "Value  ".len() + 11,
                font_size: 24,
                text_color: ColorToken::OnSurface
            )
            Text (
                style: CENTERED_LABEL,
                max_width: 260,
                text: ${ format_args!("effect observed {} updates", clabel.get()) },
                capacity: "effect observed  updates".len() + 11,
                text_color: ColorToken::OnSurfaceVariant
            )
            Button (
                "Bump value",
                style: PRIMARY_ACTION,
                font_size: 16,
                width: Dimension::FULL,
                max_width: 180
            ) on Tap { bump.update(|v| *v += 1); }
        }
    };
    effect_with_widget(panel, move || {
        let _ = value.get();
        changes.update(|count| *count += 1);
    });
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

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(360, 260);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/state_effect.rs"]
mod tests;
