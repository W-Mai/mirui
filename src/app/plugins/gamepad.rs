use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::World;
use crate::input::gamepad::{
    DEFAULT_DEADZONE, GamepadBackend, GamepadSnapshot, Gamepads, MAX_GAMEPADS, NullGamepadBackend,
};
use crate::surface::{HostCapabilities, InputDeviceKind};
use crate::types::Fixed;

/// Polls a [`GamepadBackend`] once per tick into the zero-allocation
/// [`Gamepads`] resource and clears held inputs on suspend.
///
/// **Inserts**
/// - resource: [`Gamepads`]
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `build` / `on_tick` / `on_suspend`
pub struct GamepadPlugin<B: GamepadBackend = NullGamepadBackend> {
    backend: B,
    deadzone: Fixed,
}

impl Default for GamepadPlugin<NullGamepadBackend> {
    fn default() -> Self {
        Self::new(NullGamepadBackend)
    }
}

impl<B: GamepadBackend> GamepadPlugin<B> {
    pub const fn new(backend: B) -> Self {
        Self {
            backend,
            deadzone: DEFAULT_DEADZONE,
        }
    }

    /// Overrides the radial analog stick deadzone (default [`DEFAULT_DEADZONE`]).
    pub const fn deadzone(mut self, deadzone: Fixed) -> Self {
        self.deadzone = deadzone;
        self
    }
}

impl<B: GamepadBackend + 'static> Plugin for GamepadPlugin<B> {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        let mut gamepads = Gamepads::new();
        gamepads.set_deadzone(self.deadzone);
        app.world.insert_resource(gamepads);
    }

    fn on_tick(&mut self, world: &mut World) {
        let mut snapshots = [GamepadSnapshot::default(); MAX_GAMEPADS];
        self.backend.poll(&mut snapshots);
        let any_active = world
            .resource_mut::<Gamepads>()
            .is_some_and(|pads| pads.update_all(&snapshots));
        if any_active && let Some(caps) = world.resource_mut::<HostCapabilities>() {
            caps.last_input = InputDeviceKind::Gamepad;
        }
    }

    fn on_suspend(&mut self, world: &mut World) {
        if let Some(pads) = world.resource_mut::<Gamepads>() {
            pads.clear_all();
        }
    }
}
