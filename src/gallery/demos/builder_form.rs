//! Typed widget builders with reactive properties and events, composed through App without the UI DSL.

#[cfg(feature = "std")]
use crate::app::{App, RendererFactory};
use crate::ecs::Entity;
use crate::input::event::contract::Event;
#[cfg(feature = "std")]
use crate::prelude::plugin::FpsSummaryPlugin;
use crate::surface::Surface;
use crate::types::{Color, Dimension, Fixed};
use crate::ui::Style;
use crate::ui::layout::{AlignItems, FlexDirection, JustifyContent, LayoutStyle, Padding};
use crate::ui::property::prop;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::{Button, ParagraphStyle, ProgressBar, Slider, Switch, Text};

#[crate::model]
struct Controls {
    #[observe]
    level: Fixed,
    #[observe]
    notifications: bool,
}

#[crate::model]
impl Controls {
    fn set_level(&mut self, level: Fixed) {
        self.level = level;
    }

    fn set_notifications(&mut self, enabled: bool) {
        self.notifications = enabled;
    }

    fn reset(&mut self) {
        self.level = Fixed::ZERO;
        self.notifications = false;
    }
}

#[crate::event]
fn level_changed(
    input: event!(crate::ui::widgets::slider::ValueChanged),
    controls: model!(Controls),
) {
    controls.set_level(input.new);
}

#[crate::event]
fn toggled(input: event!(crate::ui::widgets::switch::Toggled), controls: model!(Controls)) {
    controls.set_notifications(input.now);
}

#[crate::event]
fn reset(controls: model!(Controls)) {
    controls.reset();
}

fn column_style() -> Style {
    Style {
        layout: LayoutStyle {
            direction: FlexDirection::Column,
            grow: Fixed::from_int(1),
            justify: JustifyContent::Center,
            align: AlignItems::Center,
            padding: Padding::all(20),
            row_gap: Dimension::px(14),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn row_style(height: i32) -> Style {
    Style {
        layout: LayoutStyle {
            width: Dimension::FULL,
            max_width: Dimension::px(420),
            height: Dimension::px(height),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    #[cfg(feature = "std")]
    {
        app.add_plugin(FpsSummaryPlugin::default());
        crate::gallery::showcase_theme::install_sample(app);
    }

    //~focus-start
    let controls = app
        .add_model(Controls {
            level: Fixed::from_int(60),
            notifications: false,
        })
        .finish();
    app.compose(parent, |tree| {
        tree.children(column_style(), |c| {
            c.spawn(
                Text::build("Builder API")
                    .style(Style {
                        font_size: 20.into(),
                        ..row_style(32)
                    })
                    .paragraph(ParagraphStyle::label_start()),
            );
            c.spawn(
                Text::build("Level and notifications")
                    .style(Style {
                        font_size: 13.into(),
                        text_color: ColorToken::OnSurfaceVariant.into(),
                        ..row_style(26)
                    })
                    .paragraph(ParagraphStyle::label_start()),
            );
            let source = controls.clone();
            c.spawn(
                Slider::build(Fixed::ZERO, Fixed::from_int(100))
                    .style(row_style(32))
                    .bind_property::<prop::SliderValue>(move || source.level())
                    .on_event(
                        Slider::ValueChanged,
                        level_changed::callback(controls.clone()),
                    )
                    .fill_color(ColorToken::Primary)
                    .thumb_color(Color::rgb(245, 246, 248))
                    .track_color(ColorToken::Outline),
            );
            c.children(
                Style {
                    layout: LayoutStyle {
                        direction: FlexDirection::Row,
                        align: AlignItems::Center,
                        column_gap: Dimension::px(12),
                        ..row_style(34).layout
                    },
                    ..Default::default()
                },
                |row| {
                    row.spawn(
                        Text::build("Notifications")
                            .style(Style {
                                layout: LayoutStyle {
                                    grow: Fixed::ONE,
                                    height: Dimension::px(28),
                                    ..Default::default()
                                },
                                ..Default::default()
                            })
                            .paragraph(ParagraphStyle::label_start()),
                    );
                    let source = controls.clone();
                    row.spawn(
                        Switch::build()
                            .off_color(ColorToken::Outline)
                            .thumb_color(Color::rgb(245, 246, 248))
                            .bind_property::<prop::SwitchOn>(move || source.notifications())
                            .on_event(Switch::Toggled, toggled::callback(controls.clone()))
                            .style(Style {
                                layout: LayoutStyle {
                                    width: Dimension::px(56),
                                    height: Dimension::px(28),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                    );
                },
            );
            let source = controls.clone();
            c.spawn(
                ProgressBar::build()
                    .bind_property::<prop::ProgressValue>(move || {
                        source.level() / Fixed::from_int(100)
                    })
                    .style(row_style(12))
                    .track_color(ColorToken::Outline)
                    .fill_color(ColorToken::Primary),
            );
            c.spawn((
                Button::build()
                    .style(Style {
                        border_radius: Fixed::from_int(22),
                        text_color: ColorToken::OnSurface.into(),
                        ..row_style(44)
                    })
                    .normal_color(ColorToken::Outline)
                    .pressed_color(ColorToken::SurfaceVariant)
                    .on_event(
                        crate::input::event::gesture::Tap::EVENT,
                        reset::callback(controls),
                    ),
                Text::label("Reset"),
            ));
        })
    });
    //~focus-end
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(420, 360);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/builder_form.rs"]
mod tests;
