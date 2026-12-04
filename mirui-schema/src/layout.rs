//! Wire codes of the flex layout enums in `mirui::ui::layout`.

use crate::wire::wire_enum;

wire_enum!(FlexDirection { Row, Column, Stack });
wire_enum!(FlexWrap { NoWrap, Wrap });
wire_enum!(JustifyContent {
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
});
wire_enum!(AlignItems {
    FlexStart,
    FlexEnd,
    Center,
    Stretch,
});
wire_enum!(Position { Flex, Absolute });
