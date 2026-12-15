//! Input feedback plugin — wires the cursor and rotary overlay
//! [`crate::input::feedback`] systems and views into [`App`].
//!
//! Cursor entity is lazily spawned by `cursor_feedback_system` on the
//! first [`PointerCursor`](crate::input::event::PointerCursor). Rotary entity is spawned eagerly in this
//! plugin's `pre_render` once `WidgetRoot` is set, so its absolute
//! Style is in place before the rotary system runs.

use crate::app::plugin::Plugin;
use crate::app::{App, RendererFactory};
use crate::ecs::World;
use crate::input::event::input::InputEvent;
use crate::input::feedback::{
    InputFeedback, InputFeedbackInput, cursor, input as feedback_input, rotary,
};
use crate::surface::Surface;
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

impl<B, F> Plugin<B, F> for InputFeedbackPlugin
where
    B: Surface,
    F: RendererFactory<B>,
{
    fn build(&mut self, app: &mut App<B, F>) {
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
mod tests {
    use super::*;
    use crate::ecs::Entity;
    use crate::input::feedback::{OverlayCursor, OverlayRotary};
    use crate::ui::view::ViewRegistry;
    use crate::ui::{Children, WidgetRoot};

    type TestSurface = crate::surface::framebuf::FramebufSurface<crate::app::HeadlessFlush>;

    fn make_app() -> App<TestSurface> {
        let mut app = crate::app::App::headless(64, 64);
        app.with_widget(crate::ui::widgets::text::view());
        app
    }

    fn child_with<C: 'static>(world: &World, root: Entity) -> Option<Entity> {
        let children = world.get::<Children>(root)?;
        children
            .0
            .iter()
            .copied()
            .find(|e| world.get::<C>(*e).is_some())
    }

    #[test]
    fn build_inserts_resources_and_views() {
        let mut app = make_app();
        app.add_plugin(InputFeedbackPlugin::new());

        assert!(app.world.resource::<InputFeedback>().is_some());
        assert!(app.world.resource::<InputFeedbackInput>().is_some());
        let reg = app.world.resource::<ViewRegistry>().unwrap();
        let names: alloc::vec::Vec<&str> = reg.iter().map(|v| v.name()).collect();
        assert!(names.contains(&"input_feedback_cursor"));
        assert!(names.contains(&"input_feedback_rotary"));
    }

    #[test]
    fn overlay_views_have_priority_above_builtin_widgets() {
        let mut app = make_app();
        app.add_plugin(InputFeedbackPlugin::new());
        let reg = app.world.resource::<ViewRegistry>().unwrap();
        // Built-in widgets cap at priority 80 (Text). Overlays must come last.
        let names: alloc::vec::Vec<&str> = reg.paint_iter().map(|v| v.name()).collect();
        let cursor_idx = names
            .iter()
            .position(|n| *n == "input_feedback_cursor")
            .unwrap();
        let rotary_idx = names
            .iter()
            .position(|n| *n == "input_feedback_rotary")
            .unwrap();
        let text_idx = names.iter().position(|n| *n == "Text").unwrap();
        assert!(cursor_idx > text_idx);
        assert!(rotary_idx > text_idx);
    }

    #[test]
    fn pre_render_lazy_spawns_rotary_after_root_set() {
        let mut app = make_app();
        let root = app.world.spawn_empty();
        app.world.insert(root, crate::ui::Widget::default());
        app.world.insert(root, crate::ui::Style::default());
        app.world.insert_resource(WidgetRoot(root));
        app.add_plugin(InputFeedbackPlugin::new());
        // build() runs immediately on add_plugin, but plugin's pre_render hasn't
        // fired yet because no render frame happened.
        assert!(child_with::<OverlayRotary>(&app.world, root).is_none());

        let mut plugin = InputFeedbackPlugin::new();
        plugin.ensure_rotary_spawned(&mut app.world);

        assert!(child_with::<OverlayRotary>(&app.world, root).is_some());
    }

    #[test]
    fn cursor_overlay_not_eagerly_spawned() {
        // Cursor entity must wait for first PointerCursor; otherwise the
        // ESP rotary-only path leaks an unused entity into every frame.
        let mut app = make_app();
        let root = app.world.spawn_empty();
        app.world.insert(root, crate::ui::Widget::default());
        app.world.insert(root, crate::ui::Style::default());
        app.world.insert_resource(WidgetRoot(root));
        app.add_plugin(InputFeedbackPlugin::new());
        let mut plugin = InputFeedbackPlugin::new();
        plugin.ensure_rotary_spawned(&mut app.world);

        assert!(child_with::<OverlayCursor>(&app.world, root).is_none());
    }
}
