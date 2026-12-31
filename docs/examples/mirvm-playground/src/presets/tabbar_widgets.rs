use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::ui::icons::{ICON_CHECK, ICON_HEART, ICON_HOME, ICON_PLAY, ICON_STAR};
use mirui::ui::widgets::{
    Checkbox, Icon, ParagraphStyle, ProgressBar, Slider, Switch, TabBar, TabContent, Text,
};

const TAB_ITEM: StylePreset<Text> = style! {
    text_color: ColorToken::OnSurface,
    grow: 1,
    height: Dimension::FULL,
    paragraph: ParagraphStyle::label(),
};

#[model(export)]
pub struct WidgetLab {
    #[observe]
    pub tab: u8,
    #[observe]
    pub level: Fixed,
    #[observe]
    pub enabled: bool,
    #[observe]
    pub starred: bool,
}

#[model]
impl WidgetLab {
    pub fn new() -> Self {
        Self {
            tab: 0,
            level: 64.into(),
            enabled: true,
            starred: true,
        }
    }

    pub fn select_tab(&mut self, t: u8) {
        self.tab = t;
    }

    pub fn set_level(&mut self, v: Fixed) {
        self.level = v.clamp(Fixed::ZERO, 100.into());
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
    }

    pub fn set_starred(&mut self, on: bool) {
        self.starred = on;
    }
}

#[compose(export)]
pub fn panel(state: model!(WidgetLab)) -> Entity {
    ui! {
        Scroll (frame: Dimension::FULL) [
            ScrollConfig {
                direction: ScrollAxis::Both,
                ..Default::default()
            },
        ] {
            Column (
                min_width: 128,
                min_height: 128,
                frame: Dimension::FULL,
                id: "widgets",
                padding: @(width, height) { Padding::all((width.min(height) / 18).clamp(4.into(), 14.into())) },
                row_gap: @height { (height / 24).clamp(4.into(), 10.into()) },
                bg_color: ColorToken::Surface,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) {
                Row (
                    visible: @(parent.width, parent.height) { parent.width >= 210 && parent.height >= 200 },
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 6, align: AlignItems::Center) {
                        Icon (path: ICON_HOME, color: ColorToken::Primary, frame: 16)
                        Text (
                            font_size: 13,
                            text_color: ColorToken::OnSurface,
                            "WIDGETS & TABBAR"
                        )
                    }
                    if ${ state.starred() } {
                        Icon (path: ICON_STAR, color: ColorToken::Primary, frame: 16)
                    } else {
                        Icon (path: ICON_HEART, color: ColorToken::Error, frame: 16)
                    }
                }
                TabBar (
                    id: "lab_tabs",
                    width: Dimension::FULL,
                    height: @parent.height { if parent.height < 200 { 20 } else { 32 } },
                    font_size: @parent.width { if parent.width < 190 { 8_u16 } else { 12_u16 } },
                    count: 3,
                    selected: ${ state.tab() },
                    indicator_color: ColorToken::Primary,
                    indicator_height: 3
                ) {
                    Text ("Controls", style: TAB_ITEM)
                    Text ("Icons", style: TAB_ITEM)
                    Text ("Status", style: TAB_ITEM)
                } on SelectionChanged { state.select_tab(event.new); }
                Stack (
                    width: Dimension::FULL,
                    grow: 1,
                    border_radius: 8,
                    bg_color: ColorToken::SurfaceVariant
                ) {
                    Column (
                        padding: @(id(widgets).width, id(widgets).height) {
                            if widgets.width < 190 || widgets.height < 200 {
                                Padding::all(4)
                            } else {
                                Padding::all(12)
                            }
                        },
                        row_gap: @id(widgets).height { if widgets.height < 200 { 3 } else { 10 } },
                        font_size: @id(widgets).width { if widgets.width < 190 { 9_u16 } else { 12_u16 } }
                    ) [
                        TabContent {
                            tab_bar: id("lab_tabs"),
                            index: 0,
                        },
                    ] {
                        Row (
                            width: Dimension::FULL,
                            align: AlignItems::Center,
                            justify: JustifyContent::SpaceBetween
                        ) {
                            Text (text_color: ColorToken::OnSurface, "Power Output")
                            Switch (
                                frame: (44, 24),
                                off_color: ColorToken::Outline,
                                on: ${ state.enabled() }
                            ) on Toggled { state.set_enabled(event.now); }
                        }
                        Row (
                            width: Dimension::FULL,
                            align: AlignItems::Center,
                            justify: JustifyContent::SpaceBetween
                        ) {
                            Text (text_color: ColorToken::OnSurface, "Favorite Star")
                            Checkbox (
                                frame: 20,
                                border_radius: 5,
                                border: (ColorToken::Outline, 1),
                                unchecked_color: ColorToken::Surface,
                                checked: ${ state.starred() }
                            ) on Toggled { state.set_starred(event.now); }
                        }
                        Slider (
                            frame: (Dimension::FULL, 18),
                            min: 0,
                            max: 100,
                            value: ${ state.level() }
                        ) on ValueChanged { state.set_level(event.new); }
                        ProgressBar (
                            frame: (Dimension::FULL, 8),
                            value: ${ state.level() / 100 }
                        )
                    }
                    Row (
                        padding: 4,
                        gap: 3,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) [
                        TabContent {
                            tab_bar: id("lab_tabs"),
                            index: 1,
                        },
                    ] {
                        Icon (path: ICON_HOME, color: ColorToken::Primary, frame: 18)
                        Icon (path: ICON_STAR, color: ColorToken::Secondary, frame: 18)
                        Icon (path: ICON_HEART, color: ColorToken::Error, frame: 18)
                        Icon (path: ICON_PLAY, color: ColorToken::Success, frame: 18)
                        Icon (path: ICON_CHECK, color: ColorToken::OnSurface, frame: 18)
                    }
                    Column (padding: 6, gap: 4) [
                        TabContent {
                            tab_bar: id("lab_tabs"),
                            index: 2,
                        },
                    ] {
                        Text (
                            capacity: 32,
                            font_size: 13,
                            text_color: ColorToken::Primary,
                            ${ format_args!("Level: {}%", state.level().to_int()) }
                        )
                        Text (
                            capacity: 32,
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${ format_args!("Output: {} · Star: {}", state.enabled(), state.starred()) }
                        )
                    }
                }
            }
        }
    }
}

#[preview(name = "Widgets · Dark", size = (380, 260), theme = "dark")]
#[preview(name = "Widgets · Light", size = (380, 260), theme = "light")]
pub fn widgets_preview(state: model!(WidgetLab)) -> Entity {
    ui! {
        panel (state)
    }
}
