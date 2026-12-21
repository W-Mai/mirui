use super::*;
use crate::app::App;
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
