use super::state::{ACCENT, FormProgress, FormSlider};
use crate::gallery::sample_style::PRIMARY_ACTION;
use crate::gallery::sample_widgets::{NUMBERED_ROW_HEIGHT, create_numbered_row};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::prelude::*;
use crate::ui::OffscreenRender;
use crate::ui::widgets::{ParagraphStyle, TabContent, Text};

const ITEM_COUNT: u32 = 50;
const FORM_BUTTON: StylePreset = style!(grow: 1, height: 40, border_radius: 20);

const TAB_PANEL: StylePreset = style!(
    left: 0,
    top: 0,
    frame: Dimension::FULL,
    bg_color: ColorToken::SurfaceVariant
);

#[compose]
pub fn build_widgets() {
    //~focus-start
    const TAB_LABEL: StylePreset<Text> = style!(
        grow: 1,
        height: Dimension::FULL,
        text_color: ColorToken::OnSurface,
        paragraph: ParagraphStyle::label()
    );
    ui! {
        Column (
            bg_color: ColorToken::Surface,
            padding: 16,
            gap: 10
        ) {
            Column (
                frame: (Dimension::FULL, 48),
                gap: 2
            ) {
                Text (
                    "Widget workbench",
                    frame: (Dimension::FULL, 28),
                    font_size: 20,
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    "List, controls and live theme",
                    frame: (Dimension::FULL, 18),
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
            }
            TabBar (
                id: "widgets_tabs",
                frame: (Dimension::FULL, 40),
                count: 3,
                indicator_height: Fixed::from_int(3),
                font_size: 14
            ) {
                Text (
                    "List",
                    id: "widgets_tab_list",
                    style: TAB_LABEL
                )
                Text (
                    "Controls",
                    id: "widgets_tab_form",
                    style: TAB_LABEL
                )
                Text (
                    "Theme",
                    id: "widgets_tab_theme",
                    style: TAB_LABEL
                )
            }
            View (
                grow: 1,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 18,
                clip_children: true
            ) {
                LazyList (
                    id: "widgets_list",
                    style: TAB_PANEL,
                    items: ITEM_COUNT,
                    item_extent: Fixed::from_int(NUMBERED_ROW_HEIGHT)
                ) [
                    TabContent {
                        tab_bar: id("widgets_tabs"),
                        index: 0,
                    },
                    ScrollOffset {
                        x: Fixed::ZERO,
                        y: Fixed::ZERO,
                    },
                    ScrollConfig {
                        direction: ScrollAxis::Vertical,
                        elastic: false,
                        ..Default::default()
                    },
                ] on CreateCell(create_numbered_row::callback(Dimension::px(14)))
                Column (
                    style: TAB_PANEL,
                    padding: 18,
                    gap: 12
                ) [
                    TabContent {
                        tab_bar: id("widgets_tabs"),
                        index: 1,
                    },
                ] {
                    Row (height: 34, align: AlignItems::Center) {
                        Text (
                            "Live controls",
                            grow: 1,
                            height: 24,
                            font_size: 16,
                            text_color: ColorToken::OnSurface,
                            paragraph: ParagraphStyle::label_start()
                        )
                        Switch (
                            id: "widgets_switch",
                            frame: (44, 24),
                            off_color: ColorToken::Outline,
                            thumb_color: Color::rgb(245, 246, 248)
                        ) [
                            OffscreenRender::default(),
                        ]
                    }
                    Text (
                        "Intensity",
                        frame: (Dimension::FULL, 16),
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Slider (
                        id: "widgets_slider",
                        frame: (Dimension::FULL, 24),
                        min: Fixed::ZERO,
                        max: Fixed::from_int(100),
                        track_color: ColorToken::Outline,
                        thumb_color: Color::rgb(245, 246, 248)
                    ) [
                        FormSlider,
                    ]
                    Row (
                        width: Dimension::FULL,
                        height: 22,
                        align: AlignItems::Center,
                        gap: 10
                    ) {
                        Spinner (
                            id: "widgets_spinner",
                            frame: 18,
                            active: true,
                            color: ColorToken::Primary,
                            track_color: ColorToken::Outline
                        )
                        ProgressBar (
                            grow: 1,
                            height: 8,
                            border_radius: 4,
                            track_color: ColorToken::Outline
                        ) [
                            FormProgress,
                        ]
                    }
                    Row (
                        height: 44,
                        align: AlignItems::Center,
                        gap: 10,
                        font_size: 15
                    ) {
                        Image (frame: 28, src: "thumbs_up")
                        Button (
                            "Apply",
                            style: PRIMARY_ACTION,
                            grow: 1,
                            height: 40,
                            border_radius: 20
                        )
                        Button (
                            "Reset",
                            style: FORM_BUTTON,
                            normal_color: ColorToken::Surface,
                            pressed_color: ColorToken::Outline,
                            text_color: ColorToken::OnSurface
                        )
                    }
                    Row (height: 32, align: AlignItems::Center, gap: 10) {
                        Text (
                            "Options",
                            grow: 1,
                            height: 24,
                            font_size: 14,
                            text_color: ColorToken::OnSurface,
                            paragraph: ParagraphStyle::label_start()
                        )
                        Checkbox (
                            frame: 24,
                            border_radius: 8,
                            checked: true,
                            checked_color: ColorToken::Primary,
                            unchecked_color: ColorToken::Outline
                        )
                        Checkbox (
                            frame: 24,
                            border_radius: 8,
                            checked_color: ColorToken::Primary,
                            unchecked_color: ColorToken::Outline
                        )
                    }
                }
                Column (
                    style: TAB_PANEL,
                    padding: 16,
                    gap: 6
                ) [
                    TabContent {
                        tab_bar: id("widgets_tabs"),
                        index: 2,
                    },
                ] {
                    Text (
                        "Semantic palette",
                        frame: (Dimension::FULL, 24),
                        font_size: 18,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Text (
                        "Primary",
                        frame: (Dimension::FULL, 15),
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                    View (
                        frame: (Dimension::FULL, 28),
                        bg_color: ColorToken::Primary,
                        border_radius: 14
                    )
                    Text (
                        "Focus",
                        frame: (Dimension::FULL, 15),
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                    View (
                        id: "widgets_focus_swatch",
                        frame: (Dimension::FULL, 28),
                        bg_color: ColorToken::Focus,
                        border_radius: 14
                    )
                    Text (
                        "Custom accent",
                        frame: (Dimension::FULL, 15),
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                    View (
                        frame: (Dimension::FULL, 28),
                        bg_color: ACCENT,
                        border_radius: 14
                    )
                    Text (
                        "Palette tokens update every three seconds.",
                        frame: (Dimension::FULL, 18),
                        font_size: 12,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                }
            }
        }
    };
    //~focus-end
}
