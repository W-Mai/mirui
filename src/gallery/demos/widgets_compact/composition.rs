use super::binding::{ROW_HEIGHT, VIRTUAL_ITEM_COUNT, create_row};
use super::style::{CompactTheme, bitmap_label};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::prelude::*;
use crate::render::font::FontToken;
use crate::ui::Theme;
use crate::ui::widgets::{ButtonSize, TabContent, TextAlign};

#[compose]
pub fn build_widgets() {
    let progress = Signal::new(Fixed::from_ratio(62, 100));
    let progress_from_slider = progress.clone();

    ui! {
        View (
            id: "compact_widgets_shell",
            direction: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                super::compact_layout::shell_direction(
                    compact_widgets_shell.width,
                    compact_widgets_shell.height,
                )
            },
            padding: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                super::compact_layout::padding(
                    compact_widgets_shell.width,
                    compact_widgets_shell.height,
                    4,
                    6,
                )
            },
            row_gap: 4,
            column_gap: 4,
            bg_color: ColorToken::Surface
        ) {
            View (
                id: "compact_widgets_header",
                width: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                    super::compact_layout::header_width(
                        compact_widgets_shell.width,
                        compact_widgets_shell.height,
                        30,
                    )
                },
                height: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                    super::compact_layout::header_height(
                        compact_widgets_shell.width,
                        compact_widgets_shell.height,
                    )
                },
                direction: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                    super::compact_layout::header_direction(
                        compact_widgets_shell.width,
                        compact_widgets_shell.height,
                    )
                },
                style: StylePreset::CENTER,
                row_gap: 3,
                column_gap: 4
            ) {
                View (
                    id: "compact_widgets_marker",
                    width: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        super::compact_layout::marker_width(
                            compact_widgets_shell.width,
                            compact_widgets_shell.height,
                        )
                    },
                    height: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        super::compact_layout::marker_height(
                            compact_widgets_shell.width,
                            compact_widgets_shell.height,
                        )
                    },
                    bg_color: ColorToken::Primary,
                    border_radius: 2
                )
                Text (
                    id: "compact_widgets_title",
                    "WIDGETS",
                    grow: 1,
                    width: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        super::compact_layout::title_width(
                            compact_widgets_shell.width,
                            compact_widgets_shell.height,
                        )
                    },
                    height: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        super::compact_layout::title_height(
                            compact_widgets_shell.width,
                            compact_widgets_shell.height,
                        )
                    },
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: ColorToken::OnSurface,
                    paragraph: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        bitmap_label(
                            super::compact_layout::text_align(
                                compact_widgets_shell.width,
                                compact_widgets_shell.height,
                            ),
                        )
                    }
                )
                Text (
                    id: "compact_widgets_mode",
                    "AUTO",
                    width: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        super::compact_layout::mode_width(
                            compact_widgets_shell.width,
                            compact_widgets_shell.height,
                            30,
                        )
                    },
                    height: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        super::compact_layout::mode_height(
                            compact_widgets_shell.width,
                            compact_widgets_shell.height,
                        )
                    },
                    font: FontToken::Default,
                    font_size: 6,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                        bitmap_label(
                            super::compact_layout::mode_align(
                                compact_widgets_shell.width,
                                compact_widgets_shell.height,
                            ),
                        )
                    }
                )
            }
            Column (
                id: "compact_widgets_body",
                style: StylePreset::EXPAND,
                width: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                    super::compact_layout::content_width(
                        compact_widgets_shell.width,
                        compact_widgets_shell.height,
                    )
                },
                height: @(id(compact_widgets_shell).width, id(compact_widgets_shell).height) {
                    super::compact_layout::content_height(
                        compact_widgets_shell.width,
                        compact_widgets_shell.height,
                    )
                },
                gap: 4
            ) {
                TabBar (
                    id: "compact_widgets_tabs",
                    frame: (Dimension::FULL, 20),
                    count: 3,
                    indicator_height: Fixed::from_int(2),
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8,
                    clip_children: true
                ) {
                    Text (
                        id: "compact_tab_list",
                        "LIST",
                        grow: 1,
                        height: 20,
                        font: FontToken::Default,
                        font_size: 6,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: bitmap_label(TextAlign::Center)
                    )
                    Text (
                        id: "compact_tab_controls",
                        "CTRL",
                        grow: 1,
                        height: 20,
                        font: FontToken::Default,
                        font_size: 6,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: bitmap_label(TextAlign::Center)
                    )
                    Text (
                        id: "compact_tab_color",
                        "THEME",
                        grow: 1,
                        height: 20,
                        font: FontToken::Default,
                        font_size: 6,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: bitmap_label(TextAlign::Center)
                    )
                }
                View (
                    grow: 1,
                    width: Dimension::FULL,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 10,
                    clip_children: true
                ) {
                    LazyList (
                        id: "compact_widgets_list",
                        style: StylePreset::OVERLAY,
                        bg_color: ColorToken::SurfaceVariant,
                        items: VIRTUAL_ITEM_COUNT,
                        item_extent: Fixed::from_int(ROW_HEIGHT)
                    ) [
                        TabContent {
                            tab_bar: id("compact_widgets_tabs"),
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
                    ] on CreateCell(create_row::callback())
                    Column (
                        style: StylePreset::OVERLAY,
                        padding: 6,
                        gap: 4,
                        bg_color: ColorToken::SurfaceVariant
                    ) [
                        TabContent {
                            tab_bar: id("compact_widgets_tabs"),
                            index: 1,
                        },
                    ] {
                        Row (height: 14, align: AlignItems::Center) {
                            Text (
                                "LIVE",
                                grow: 1,
                                height: 14,
                                font: FontToken::Default,
                                font_size: 6,
                                text_color: ColorToken::OnSurface,
                                paragraph: bitmap_label(TextAlign::Start)
                            )
                            Switch (id: "compact_widgets_switch", frame: (28, 14), on: true)
                        }
                        Slider (
                            id: "compact_widgets_slider",
                            frame: (Dimension::FULL, 10),
                            min: Fixed::ZERO,
                            max: Fixed::from_int(100),
                            value: Fixed::from_int(62)
                        ) on ValueChanged { progress_from_slider.set(event.new / Fixed::from_int(100)); }
                        ProgressBar (
                            id: "compact_widgets_progress",
                            frame: (Dimension::FULL, 5),
                            border_radius: 2,
                            value: ${ progress.get() }
                        )
                        Row (grow: 1, align: AlignItems::Center, gap: 5) {
                            Button (
                                size: ButtonSize::Custom,
                                grow: 1,
                                height: 18,
                                border_radius: 7,
                                normal_color: ColorToken::Primary,
                                pressed_color: ColorToken::Success,
                                text_color: ColorToken::OnPrimary
                            ) {
                                Text (
                                    "RUN",
                                    grow: 1,
                                    height: 18,
                                    font: FontToken::Default,
                                    font_size: 6,
                                    text_color: ColorToken::OnPrimary,
                                    paragraph: bitmap_label(TextAlign::Center)
                                )
                            }
                            Button (
                                size: ButtonSize::Custom,
                                grow: 1,
                                height: 18,
                                border_radius: 7,
                                normal_color: ColorToken::Surface,
                                pressed_color: ColorToken::Primary,
                                text_color: ColorToken::OnSurface
                            ) {
                                Text (
                                    "RESET",
                                    grow: 1,
                                    height: 18,
                                    font: FontToken::Default,
                                    font_size: 6,
                                    text_color: ColorToken::OnSurface,
                                    paragraph: bitmap_label(TextAlign::Center)
                                )
                            }
                        }
                    }
                    Column (
                        style: StylePreset::OVERLAY,
                        padding: 6,
                        gap: 4,
                        bg_color: ColorToken::SurfaceVariant
                    ) [
                        TabContent {
                            tab_bar: id("compact_widgets_tabs"),
                            index: 2,
                        },
                    ] {
                        Text (
                            "SEMANTIC TOKENS",
                            frame: (Dimension::FULL, 10),
                            font: FontToken::Default,
                            font_size: 6,
                            text_color: ColorToken::OnSurface,
                            paragraph: bitmap_label(TextAlign::Start)
                        )
                        Row (grow: 1, gap: 4) {
                            View (grow: 1, bg_color: ColorToken::Primary, border_radius: 5)
                            View (grow: 1, bg_color: ColorToken::Success, border_radius: 5)
                            View (grow: 1, bg_color: ColorToken::Error, border_radius: 5)
                        }
                        Row (frame: (Dimension::FULL, 18), gap: 4) {
                            Button (
                                id: "compact_theme_light",
                                size: ButtonSize::Custom,
                                grow: 1,
                                height: 18,
                                border_radius: 6,
                                normal_color: ColorToken::Primary,
                                pressed_color: ColorToken::Success,
                                text_color: ColorToken::OnPrimary
                            ) [
                                CompactTheme(Theme::light()),
                            ] {
                                Text (
                                    "LIGHT",
                                    grow: 1,
                                    height: 18,
                                    font: FontToken::Default,
                                    font_size: 6,
                                    text_color: ColorToken::OnPrimary,
                                    paragraph: bitmap_label(TextAlign::Center)
                                )
                            } on Tap(|event: event!(Tap), rows: query!(CompactTheme), commands: commands!()| {
                                let theme = rows.get(event.target).map(|choice| choice.0.clone());
                                if let Some(theme) = theme {
                                    commands.set_theme(theme);
                                }
                            })
                            Button (
                                id: "compact_theme_dark",
                                size: ButtonSize::Custom,
                                grow: 1,
                                height: 18,
                                border_radius: 6,
                                normal_color: ColorToken::Surface,
                                pressed_color: ColorToken::Primary,
                                text_color: ColorToken::OnSurface
                            ) [
                                CompactTheme(Theme::dark()),
                            ] {
                                Text (
                                    "DARK",
                                    grow: 1,
                                    height: 18,
                                    font: FontToken::Default,
                                    font_size: 6,
                                    text_color: ColorToken::OnSurface,
                                    paragraph: bitmap_label(TextAlign::Center)
                                )
                            } on Tap(|event: event!(Tap), rows: query!(CompactTheme), commands: commands!()| {
                                let theme = rows.get(event.target).map(|choice| choice.0.clone());
                                if let Some(theme) = theme {
                                    commands.set_theme(theme);
                                }
                            })
                        }
                    }
                }
            }
        }
    };
}
