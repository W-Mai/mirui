use super::*;
use crate::ui::Children;
use crate::ui::widgets::Text;

#[test]
fn build_widgets_smoke() {
    let mut app = App::headless(64, 64);
    let parent = app.spawn_root().id();
    app.compose(parent, build_widgets());
    let world = &app.world;
    assert!(
        world
            .get::<Children>(parent)
            .is_some_and(|c| !c.0.is_empty())
    );
    // The reactive Text's first run must seed real content at build time,
    // not leave the label empty until the first event.
    let label = world.find_by_id("stats_label").expect("stats_label exists");
    let text = world.get::<Text>(label).expect("label has Text");
    assert!(
        !text.resolve(world.resource()).is_empty(),
        "reactive Text shows its initial value"
    );
}
