use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, Text, TextAlign};

fn landscape(width: Fixed, height: Fixed) -> bool {
    width > height + Fixed::from_int(16)
}

pub(super) fn shell_style(width: Fixed, height: Fixed, narrow: i32, regular: i32) -> StylePreset {
    let dir = if landscape(width, height) {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    };
    let pad = if width.min(height) < 112 {
        narrow
    } else {
        regular
    };
    style! {
        direction: dir,
        padding: Padding::px(pad),
    }
}

pub(super) fn header_style(width: Fixed, height: Fixed, landscape_width: i32) -> StylePreset {
    if landscape(width, height) {
        style! {
            width: landscape_width,
            height: Dimension::FULL,
            direction: FlexDirection::Column,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
        }
    } else {
        const PORTRAIT: StylePreset = style! {
            width: Dimension::FULL,
            height: 14,
            direction: FlexDirection::Row,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
        };
        PORTRAIT
    }
}

pub(super) fn content_style(width: Fixed, height: Fixed) -> StylePreset {
    if landscape(width, height) {
        const LANDSCAPE: StylePreset = style! {
            grow: 1,
            min_width: 0,
            min_height: 0,
            width: Dimension::Auto,
            height: Dimension::FULL,
        };
        LANDSCAPE
    } else {
        const PORTRAIT: StylePreset = style! {
            grow: 1,
            min_width: 0,
            min_height: 0,
            width: Dimension::FULL,
            height: Dimension::Auto,
        };
        PORTRAIT
    }
}

pub(super) fn marker_frame(width: Fixed, height: Fixed) -> (Dimension, Dimension) {
    if landscape(width, height) {
        (Dimension::px(10), Dimension::px(4))
    } else {
        (Dimension::px(4), Dimension::px(10))
    }
}

pub(super) fn title_style(
    width: Fixed,
    height: Fixed,
    label: fn(TextAlign) -> ParagraphStyle,
) -> StylePreset<Text> {
    if landscape(width, height) {
        style! {
            width: Dimension::FULL,
            height: Dimension::Auto,
            paragraph: label(TextAlign::Center),
        }
    } else {
        style! {
            width: Dimension::Auto,
            height: 14,
            paragraph: label(TextAlign::Start),
        }
    }
}

pub(super) fn mode_style(
    width: Fixed,
    height: Fixed,
    portrait_width: i32,
    label: fn(TextAlign) -> ParagraphStyle,
) -> StylePreset<Text> {
    if landscape(width, height) {
        style! {
            width: Dimension::FULL,
            height: 12,
            paragraph: label(TextAlign::Center),
        }
    } else {
        style! {
            width: portrait_width,
            height: 14,
            paragraph: label(TextAlign::End),
        }
    }
}
