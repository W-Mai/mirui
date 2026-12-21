use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::MonoClock;

/// Publishes `core::time::clock_now_ns` as the `MonoClock` resource so
/// ECS systems can read frame timing without knowing about the process
/// clock. std auto-anchors its epoch on first read even without this
/// plugin — installing it is only about exposing time to ECS-level
/// consumers.
///
/// **Inserts**
/// - resource: `MonoClock`
#[derive(Default)]
pub struct StdInstantClockPlugin;

impl Plugin for StdInstantClockPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        app.world
            .insert_resource(MonoClock::new(crate::core::time::clock_now_ns));
    }
}
