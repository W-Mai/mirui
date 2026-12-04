//! Wire codes of the enums accepted by input enchants.

use crate::wire::wire_enum;

wire_enum!(PointerFocus {
    Automatic,
    Preserve,
});
wire_enum!(TouchAction {
    Auto,
    None,
    PanX,
    PanY,
});
wire_enum!(ScrollAxis {
    Vertical,
    Horizontal,
    Both,
});
