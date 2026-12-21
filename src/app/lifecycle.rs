//! App lifecycle state types.
//!
//! `App` owns the suspend/resume and quit state machines and exposes
//! `App::suspend` / `App::resume` / `App::request_exit` directly. Plugins,
//! systems, and event handlers driving transitions insert [`SuspendRequest`] or
//! [`AppExit`] into `World` (or call `commands.suspend()` / `commands.resume()`
//! / `commands.request_exit()`); `App` applies them at input and frame
//! boundaries. Typed lifecycle notifications follow the completed transition
//! and plugin hooks.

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
/// Insert via `commands.request_exit()` inside a `#[system]` or `#[event]`, or
/// call [`crate::app::App::request_exit`]. `App` runs the full quit sequence
/// (cancelling active input, dispatching [`crate::input::event::lifecycle::Quit`],
/// and calling `Plugin::on_quit`) before exiting its loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppExit;

impl crate::ecs::CommandCapacity {
    /// Reserve a programmatic application exit request (`commands.request_exit()`).
    pub const fn request_exit(self) -> Self {
        self.insert_resource::<AppExit>(1)
    }

    /// Reserve a programmatic application suspend request (`commands.suspend()`).
    pub const fn suspend(self) -> Self {
        self.insert_resource::<SuspendRequest>(1)
    }

    /// Reserve a programmatic application resume request (`commands.resume()`).
    pub const fn resume(self) -> Self {
        self.insert_resource::<SuspendRequest>(1)
    }
}

impl crate::ecs::commands::DeferredCommands<'_> {
    /// Request a clean application shutdown at the end of the current input or
    /// frame boundary.
    pub fn request_exit(&mut self) {
        self.insert_resource(AppExit);
    }

    /// Request transitioning the application into the suspended state at the
    /// end of the current input or frame boundary.
    pub fn suspend(&mut self) {
        self.insert_resource(SuspendRequest::Suspend);
    }

    /// Request resuming the application from suspension at the end of the
    /// current input or frame boundary.
    pub fn resume(&mut self) {
        self.insert_resource(SuspendRequest::Resume);
    }
}
