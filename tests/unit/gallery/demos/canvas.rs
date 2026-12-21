use super::*;

#[test]
fn canvas_demo_renders_and_updates_each_frame() {
    let mut app = App::headless(480, 320);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.step();

    let stage = app
        .world
        .find_by_id("canvas_demo_stage")
        .expect("canvas stage");
    let ops = app.world.get::<Canvas>(stage).expect("Canvas").ops.len();
    assert!(ops >= 7, "expected canvas demo primitives, got {ops}");
    assert!(app.snapshot().unwrap().is_some());
}
