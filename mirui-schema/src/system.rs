//! System scheduling slots.

use crate::wire::wire_enum;

wire_enum!(SystemSlot {
    SimInput,
    DeltaTime,
    InteractionState,
    Animation,
    Timer,
    ScrollInertia,
    LazyList,
    TabPages,
    Normal,
    PreRender,
});
