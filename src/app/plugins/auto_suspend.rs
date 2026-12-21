//! Bridge `InputEvent::AppSuspend` / `AppResume` from backends through
//! `SuspendRequest` so `App::tick` flips `App::suspend()` / `App::resume()`
//! the next time it drains the resource.
//!
//! Host focus and visibility notifications do not request suspension.

use crate::app::lifecycle::SuspendRequest;
use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::World;
use crate::input::event::input::InputEvent;

/// **Inserts**
/// - resource: `SuspendRequest` (only on lifecycle events; otherwise none)
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `on_event` (swallows `AppSuspend` / `AppResume`)
#[derive(Default)]
pub struct AutoSuspendPlugin;

impl Plugin for AutoSuspendPlugin {
    fn build(&mut self, _app: &mut PluginContext<'_>) {}

    fn on_event(&mut self, world: &mut World, event: &InputEvent) -> bool {
        match event {
            InputEvent::AppSuspend => {
                world.insert_resource(SuspendRequest::Suspend);
                true
            }
            InputEvent::AppResume => {
                world.insert_resource(SuspendRequest::Resume);
                true
            }
            _ => false,
        }
    }
}
