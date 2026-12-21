use crate::ecs::DeltaTimeMs;
use crate::gallery::play::post::PostModel;
use crate::prelude::*;

#[mirui_macros::system(order = Animation)]
pub(super) fn post_tick_system(model: model!(PostModel), delta: res!(DeltaTimeMs)) {
    model.advance_ms(delta.0);
}

/// A and S (or 1 and 2) flip the switches, Space starts and pauses, Enter
/// moves on, R asks to restart, and Esc opens or closes the shift list.
#[event]
pub(super) fn keyboard(input: event!(Key), model: model!(PostModel)) -> bool {
    if !input.pressed
        || input
            .modifiers
            .is_some_and(|m| m.control || m.meta || m.alt)
    {
        return false;
    }
    match input.physical {
        Some(PhysicalKey::KeyA | PhysicalKey::Digit1) => model.toggle_switch(0),
        Some(PhysicalKey::KeyS | PhysicalKey::Digit2) => model.toggle_switch(1),
        Some(PhysicalKey::Space) => model.toggle_running(),
        Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter) => model.confirm(),
        Some(PhysicalKey::KeyR) => model.open_reset(),
        Some(PhysicalKey::Escape) => model.back(),
        _ => return false,
    };
    true
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/pocket_post/input.rs"]
mod tests;
