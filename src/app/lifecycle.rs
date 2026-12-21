//! App lifecycle state types.
//!
//! `App` owns the suspend/resume and quit state machines and exposes
//! `App::suspend` / `App::resume` / `App::request_exit` directly. Plugins,
//! systems, and event handlers driving transitions insert [`SuspendRequest`] or
//! [`AppExit`] into `World` (or call `commands.exit_app()`); `App` applies them
//! at input and frame boundaries. Typed lifecycle notifications follow the
//! completed transition and plugin hooks.

/// Plugin → App bridge for triggering suspend / resume from inside an
/// event handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspendRequest {
    Suspend,
    Resume,
}

/// Resource requesting a clean application shutdown at the next input or frame
/// boundary.
///
/// Insert via `commands.exit_app()` inside a `#[system]` or `#[event]`, or call
/// [`crate::app::App::request_exit`]. `App` runs the full quit sequence
/// (cancelling active input, dispatching [`crate::input::event::lifecycle::Quit`],
/// and calling `Plugin::on_quit`) before exiting its loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppExit;

impl crate::ecs::CommandCapacity {
    /// Reserve a programmatic application exit request (`commands.exit_app()`).
    pub const fn exit_app(self) -> Self {
        self.insert_resource::<AppExit>(1)
    }
}

impl crate::ecs::commands::DeferredCommands<'_> {
    /// Request a clean application shutdown at the end of the current input or
    /// frame boundary.
    pub fn exit_app(&mut self) {
        self.insert_resource(AppExit);
    }
}
