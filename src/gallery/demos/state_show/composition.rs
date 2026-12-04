use crate::gallery::sample_style::{PRIMARY_ACTION, SECONDARY_ACTION};
use crate::prelude::*;
use crate::ui::widgets::{Button, ProgressBar, Text};

const TILE: StylePreset = style!(grow: 1, height: 60, border_radius: 18);
const MESSAGE: StylePreset =
    style!(font_size: 17, frame: (Dimension::FULL, 58), max_width: 260, border_radius: 18);

#[compose]
pub fn build_widgets() {
    let shown = Signal::new(false);
    let toggle = shown.clone();
    let cond = shown.clone();

    let mode = Signal::new(0u8);
    let cycle = mode.clone();
    let sel = mode.clone();

    //~focus-start
    ui! {
        Scroll (
            align: AlignItems::Center,
            padding: 20,
            gap: 10
        ) {
            Button (
                "Toggle branch",
                style: PRIMARY_ACTION,
                frame: (Dimension::FULL, 42),
                max_width: 220,
                border_radius: 21,
                font_size: 15
            ) on Tap { toggle.update(|v| *v = !*v); }
            if $cond {
                View (
                    style: MESSAGE,
                    bg_color: ColorToken::Success,
                    text_color: ColorToken::OnPrimary
                ) [
                    Text::label("now you see me"),
                ]
            } else {
                View (
                    style: MESSAGE,
                    bg_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurfaceVariant
                ) [
                    Text::label("hidden, tap to show"),
                ]
            }
            Button (
                "Cycle keyed layout",
                style: SECONDARY_ACTION,
                frame: (Dimension::FULL, 42),
                max_width: 220,
                border_radius: 21,
                font_size: 15
            ) on Tap { cycle.update(|m| *m = (*m + 1) % 3); }
            match $sel {
                0 => {
                    View (
                        font_size: 17,
                        frame: (Dimension::FULL, 60),
                        max_width: 260,
                        border_radius: 18,
                        bg_color: ColorToken::Outline,
                        text_color: ColorToken::OnSurface
                    ) [
                        Text::label("single card"),
                    ]
                }
                1 => {
                    Row (
                        frame: (Dimension::FULL, 60),
                        max_width: 260,
                        justify: JustifyContent::SpaceBetween,
                        align: AlignItems::Center,
                        gap: 8
                    ) {
                        View (style: TILE, bg_color: ColorToken::Outline)
                        View (style: TILE, bg_color: ColorToken::Tertiary)
                        View (style: TILE, bg_color: ColorToken::Primary)
                    }
                }
                _ => {
                    Column (
                        width: Dimension::FULL,
                        max_width: 260,
                        align: AlignItems::Stretch,
                        padding: 8,
                        gap: 6,
                        bg_color: ColorToken::SurfaceVariant,
                        border_radius: 18
                    ) {
                        Text (
                            "stacked bars",
                            height: 24,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        ProgressBar (
                            height: 12,
                            border_radius: 6,
                            value: Fixed::from_ratio(3, 10)
                        )
                        ProgressBar (
                            height: 12,
                            border_radius: 6,
                            value: Fixed::from_ratio(7, 10)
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
    use crate::app::plugins::StdInstantClockPlugin;
    app.add_plugin(StdInstantClockPlugin);
    crate::gallery::showcase_theme::install_sample(app);
    app.compose(parent, build_widgets());
}
