#[cfg(feature = "std")]
use crate::app::plugins::StdInstantClockPlugin;
use crate::gallery::sample_widgets::{NUMBERED_ROW_HEIGHT, create_numbered_row};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::prelude::*;
use crate::ui::widgets::{LazyList, Text};

const ITEM_COUNT: u32 = 1 << 16;

#[compose]
fn compose_list() -> Entity {
    ui! {
        LazyList (
            id: "lazy_list_view",
            width: Dimension::FULL,
            max_width: 420,
            grow: 1,
            items: ITEM_COUNT,
            item_extent: Fixed::from_int(NUMBERED_ROW_HEIGHT)
        ) [
            ScrollOffset {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
            ScrollConfig {
                direction: ScrollAxis::Vertical,
                elastic: true,
                ..Default::default()
            },
        ] on CreateCell(create_numbered_row::callback(Dimension::px(12)))
    }
}

#[compose]
pub fn build_widgets() {
    //~focus-start
    ui! {
        Column (
            grow: 1,
            align: AlignItems::Center,
            padding: Padding::all(16),
            row_gap: 10,
            bg_color: ColorToken::Surface
        ) {
            Column (
                frame: (Dimension::FULL, 42),
                max_width: 420,
                row_gap: 2
            ) {
                Text (
                    "Virtual list",
                    frame: (Dimension::FULL, 22),
                    font_size: 18,
                    text_color: ColorToken::OnSurface
                )
                Text (
                    "65,536 rows",
                    frame: (Dimension::FULL, 16),
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            compose_list ()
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
    app.add_plugin(StdInstantClockPlugin);
    crate::gallery::showcase_theme::install_sample(app);
    app.compose(parent, build_widgets());
}
