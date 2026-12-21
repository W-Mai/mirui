use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::World;
#[cfg(all(feature = "sdl-gamepad", not(target_arch = "wasm32")))]
use crate::input::gamepad::SdlGamepadBackend;
#[cfg(all(feature = "web-gamepad", target_arch = "wasm32"))]
use crate::input::gamepad::WebGamepadBackend;
use crate::input::gamepad::{
    DEFAULT_DEADZONE, GamepadBackend, GamepadSnapshot, Gamepads, MAX_GAMEPADS, NullGamepadBackend,
};
use crate::surface::InputDeviceKind;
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
pub struct GamepadPlugin<B: GamepadBackend> {
    backend: B,
    deadzone: Fixed,
}

impl GamepadPlugin<NullGamepadBackend> {
    /// Creates a headless gamepad plugin backed by [`NullGamepadBackend`] for
    /// tests or applications injecting [`GamepadSnapshot`]s manually.
    pub const fn headless() -> Self {
        Self::new(NullGamepadBackend)
    }
}

#[cfg(all(feature = "sdl-gamepad", not(target_arch = "wasm32")))]
impl GamepadPlugin<SdlGamepadBackend> {
    /// Creates a gamepad plugin using the compiled platform backend
    /// ([`SdlGamepadBackend`]).
    pub const fn platform() -> Self {
        Self::new(SdlGamepadBackend::new())
    }
}

#[cfg(all(feature = "web-gamepad", target_arch = "wasm32"))]
impl GamepadPlugin<WebGamepadBackend> {
    /// Creates a gamepad plugin using the compiled platform backend
    /// ([`WebGamepadBackend`]).
    pub const fn platform() -> Self {
        Self::new(WebGamepadBackend::new())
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
    pub fn with_deadzone(mut self, deadzone: impl Into<Fixed>) -> Self {
        self.deadzone = deadzone.into();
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
        if any_active {
            crate::surface::record_input_device(world, InputDeviceKind::Gamepad);
        }
    }

    fn on_suspend(&mut self, world: &mut World) {
        if let Some(pads) = world.resource_mut::<Gamepads>() {
            pads.clear_all();
        }
    }
}
