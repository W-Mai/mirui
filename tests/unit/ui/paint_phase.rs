use core::cell::Cell;

use super::*;
use crate::app::App;

#[derive(Default)]
struct Log {
    events: Cell<u32>,
    moved_out: Cell<bool>,
}

struct Probe;

impl PaintPhaseHost for Probe {
    fn before_paint(world: &mut World) {
        let log = world.resource::<Log>().unwrap();
        assert!(!log.moved_out.replace(true));
        log.events.set(log.events.get() + 1);
    }
    fn after_paint(world: &mut World) {
        let log = world.resource::<Log>().unwrap();
        assert!(log.moved_out.replace(false));
        log.events.set(log.events.get() + 1);
    }
}

#[test]
fn hosts_run_around_each_painted_frame() {
    let mut app = App::headless(16, 16);
    app.spawn_root().id();
    app.world.insert_resource(Log::default());
    PaintPhaseHosts::install::<Probe>(&mut app.world);
    PaintPhaseHosts::install::<Probe>(&mut app.world);
    app.render().unwrap();
    let log = app.world.resource::<Log>().unwrap();
    assert_eq!(log.events.get(), 2);
    assert!(!log.moved_out.get());

    // A dirty frame with nothing to paint calls neither hook.
    app.render_dirty().unwrap();
    assert_eq!(app.world.resource::<Log>().unwrap().events.get(), 2);
    app.world.insert(app.root().unwrap(), crate::ui::Hidden);
    app.render_dirty().unwrap();
    let log = app.world.resource::<Log>().unwrap();
    assert_eq!(log.events.get(), 4);

    assert!(PaintPhaseHosts::uninstall::<Probe>(&mut app.world));
    app.render().unwrap();
    assert_eq!(app.world.resource::<Log>().unwrap().events.get(), 4);
}
