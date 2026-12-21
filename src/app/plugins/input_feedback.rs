//! Input feedback plugin — wires the cursor and rotary overlay
//! [`crate::input::feedback`] systems and views into [`App`].
//!
//! Cursor entity is lazily spawned by `cursor_feedback_system` on the
//! first [`PointerCursor`](crate::input::event::PointerCursor). Rotary entity is spawned eagerly in this
//! plugin's `pre_render` once `WidgetRoot` is set, so its absolute
//! Style is in place before the rotary system runs.

use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::World;
use crate::input::event::input::InputEvent;
use crate::input::feedback::{
    InputFeedback, InputFeedbackInput, cursor, input as feedback_input, rotary,
};
use crate::ui::WidgetRoot;
use crate::ui::view::ViewRegistry;

/// Cursor + rotary visual feedback overlays. Default off; opt-in via
/// `app.add_plugin(InputFeedbackPlugin::new())`.
///
/// **Inserts**
/// - resource: `InputFeedback`, `InputFeedbackInput`
/// - system: `cursor_feedback_system`, `rotary_feedback_system` (both at `SystemSlot::Normal`)
/// - view: `input_feedback_cursor` (priority 90), `input_feedback_rotary` (priority 91)
/// - entity: `OverlayCursor` (lazy on first `PointerCursor`), `OverlayRotary` (eager via `pre_render`)
/// - hooks: `on_event` (Rotary / Wheel / `KEY_ROTARY_PRESS` → `InputFeedbackInput`),
///   `pre_render` (lazy spawn rotary entity once `WidgetRoot` is set)
pub struct InputFeedbackPlugin {
    rotary_spawned: bool,
}

impl InputFeedbackPlugin {
    pub fn new() -> Self {
        Self {
            rotary_spawned: false,
        }
    }

    /// Internal lazy spawn step. Exposed without `B/F` generics so tests
    /// can drive it without instantiating the full `Plugin<B, F>` impl.
    fn ensure_rotary_spawned(&mut self, world: &mut World) {
        if self.rotary_spawned {
            return;
        }
        if let Some(root) = world.resource::<WidgetRoot>().copied() {
            rotary::spawn_overlay_rotary(world, root.0);
            self.rotary_spawned = true;
        }
    }
}

impl Default for InputFeedbackPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for InputFeedbackPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        app.world.insert_resource(InputFeedback::enabled());
        app.world.insert_resource(InputFeedbackInput::default());
        app.add_system(cursor::cursor_feedback_system::system());
        app.add_system(rotary::rotary_feedback_system::system());
        if let Some(reg) = app.world.resource_mut::<ViewRegistry>() {
            reg.insert(cursor::view());
            reg.insert(rotary::view());
        }
    }

    fn on_event(&mut self, world: &mut World, event: &InputEvent) -> bool {
        feedback_input::record_input(world, event);
        false
    }

    fn pre_render(&mut self, world: &mut World) {
        self.ensure_rotary_spawned(world);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/app/plugins/input_feedback.rs"]
mod tests;
