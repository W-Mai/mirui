#[cfg(feature = "std")]
use crate::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use crate::input::event::focus::Focusable;
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Scrollbar};

#[compose]
pub fn build_widgets() {
    let items = [
        ("Item 0", ColorToken::Primary),
        ("Item 1", ColorToken::Secondary),
        ("Item 2", ColorToken::Tertiary),
        ("Item 3", ColorToken::OnSurfaceVariant),
        ("Item 4", ColorToken::Primary),
        ("Item 5", ColorToken::Secondary),
        ("Item 6", ColorToken::Tertiary),
        ("Item 7", ColorToken::OnSurfaceVariant),
    ];

    //~focus-start
    ui! {
        Column (
            align: AlignItems::Center,
            padding: 16,
            gap: 8,
            bg_color: ColorToken::Surface
        ) {
            Column (
                width: Dimension::FULL,
                max_width: 420,
                gap: 2
            ) {
                Text (
                    "Elastic list",
                    frame: (Dimension::FULL, 26),
                    font_size: 20,
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    "Drag, wheel, or focus + arrow / Page keys",
                    frame: (Dimension::FULL, 16),
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
            }
            Column (
                id: "scroll_demo_viewport",
                width: Dimension::FULL,
                max_width: 420,
                grow: 1,
                gap: 6,
                padding: 6,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 18
            ) [
                Focusable,
                Scrollbar::vertical(),
                ScrollOffset {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                },
                ScrollConfig {
                    direction: ScrollAxis::Vertical,
                    elastic: true,
                    keyboard: true,
                    content_height: Fixed::from_int(470),
                    content_width: Fixed::ZERO,
                    transition: None,
                },
            ] {
                walk items.iter() with item {
                    Row (
                        bg_color: ColorToken::Outline,
                        height: 52,
                        border_radius: 12,
                        padding: 16,
                        gap: 12,
                        align: AlignItems::Center
                    ) {
                        View (frame: 8, border_radius: 4, bg_color: item.1)
                        Text (
                            item.0,
                            grow: 1,
                            height: 24,
                            font_size: 15,
                            text_color: ColorToken::OnSurface,
                            paragraph: ParagraphStyle::label_start()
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
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));
    app.compose(parent, build_widgets());
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 320);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/scroll.rs"]
mod tests;
