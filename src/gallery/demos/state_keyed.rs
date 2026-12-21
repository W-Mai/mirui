extern crate alloc;

use crate::gallery::sample_style::{CENTERED_SAMPLE, PRIMARY_ACTION};
use crate::prelude::*;

#[derive(Clone, Copy)]
struct Card {
    id: u32,
    name: &'static str,
    color: ColorToken,
}

const DECK: [Card; 4] = [
    Card {
        id: 0,
        name: "Red",
        color: ColorToken::Error,
    },
    Card {
        id: 1,
        name: "Green",
        color: ColorToken::Success,
    },
    Card {
        id: 2,
        name: "Blue",
        color: ColorToken::Primary,
    },
    Card {
        id: 3,
        name: "Gold",
        color: ColorToken::OnSurfaceVariant,
    },
];

#[compose]
pub fn build_widgets() {
    let cards = Signal::new(DECK);
    let rotate = cards.clone();
    let rows = cards.clone();

    //~focus-start
    ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 12
        ) {
            Button (
                "Rotate keyed rows",
                style: PRIMARY_ACTION,
                font_size: 15,
                frame: (Dimension::FULL, 42),
                max_width: 260,
                border_radius: 21
            ) on Tap { rotate.update(|cards| cards.rotate_left(1)); }
            Column (
                id: "state_keyed_list",
                bg_color: ColorToken::SurfaceVariant,
                grow: 1,
                width: Dimension::FULL,
                max_width: 260,
                max_height: 160,
                border_radius: 18,
                padding: 6,
                gap: 6
            ) {
                walk ${ rows.get() } with card by card.id {
                    Row (
                        bg_color: ColorToken::Outline,
                        frame: (Dimension::FULL, 32),
                        padding: 7,
                        gap: 10,
                        align: AlignItems::Center,
                        border_radius: 12
                    ) {
                        View (frame: 8, border_radius: 4, bg_color: card.color)
                        Text (
                            text: card.name,
                            grow: 1,
                            font_size: 14,
                            text_color: ColorToken::OnSurface
                        )
                    }
                }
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

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(320, 320);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/state_keyed.rs"]
mod tests;
