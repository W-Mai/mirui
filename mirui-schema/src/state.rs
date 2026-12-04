//! Wire codes of the widget state, motion policy, and event reason enums.

use crate::wire::wire_enum;

wire_enum!(UserState { Disabled, Errored });
wire_enum!(InteractionState { Hovered, Pressed });
wire_enum!(MotionPolicy { Normal, Reduced });
wire_enum!(ScrollEndReason { Settled, Cancelled });
wire_enum!(PressCancelReason {
    Scroll,
    Gesture,
    Platform,
    Suspended,
    Unavailable,
});
