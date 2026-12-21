extern crate alloc;

use crate::core::reactive::{Computed, Signal};
use crate::gallery::sample_style::{CENTERED_LABEL, CENTERED_SAMPLE, PRIMARY_ACTION};
use crate::prelude::*;

#[compose]
pub fn build_widgets() {
    let n = Signal::new(2i32);
    let squared = {
        let n = n.clone();
        Computed::new(move || {
            let value = n.get();
            value * value
        })
    };
    let (inc, label) = (n.clone(), squared.clone());

    //~focus-start
    ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 14
        ) {
            Text (
                text: ${ format_args!("n × n = {}", label.get()) },
                capacity: "n × n = ".len() + 11,
                style: CENTERED_LABEL,
                max_width: 260,
                font_size: 28,
                text_color: ColorToken::OnSurface
            )
            Button (
                "Increment n",
                style: PRIMARY_ACTION,
                font_size: 16,
                width: Dimension::FULL,
                max_width: 180
            ) on Tap { inc.update(|v| *v += 1); }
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

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(360, 240);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/state_computed.rs"]
mod tests;
