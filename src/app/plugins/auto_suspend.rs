//! Bridge `InputEvent::AppSuspend` / `AppResume` from backends through
//! [`crate::app::power::PowerLevel`] (`Standby` / `Active`) so `App` applies
//! the transition cleanly on the next lifecycle boundary.
//!
//! Host focus and visibility notifications do not request suspension.

use crate::app::plugin::{Plugin, PluginContext};
use crate::app::power::{PendingPowerLevel, PowerLevel};
use crate::ecs::World;
use crate::input::event::input::InputEvent;

/// **Inserts**
/// - resource: deferred power-level request (only on lifecycle events; otherwise none)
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
                world.insert_resource(PendingPowerLevel(PowerLevel::Standby));
                true
            }
            InputEvent::AppResume => {
                world.insert_resource(PendingPowerLevel(PowerLevel::Active));
                true
            }
            _ => false,
        }
    }
}
