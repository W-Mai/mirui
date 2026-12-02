use crate::app::{App, RendererFactory};
use crate::ecs::World;
use crate::surface::{InputEvent, Surface};

/// Extend `App` with cross-cutting behaviour — stats, custom clock, logging,
/// hotkeys — without forking the run loop. `build` runs once at registration;
/// the other methods are called by `App` at the matching point in the frame
/// schedule. Any `FnMut(&mut App<B, F>)` is also a plugin via the blanket impl.
///
/// # Documentation contract
///
/// Every plugin's docstring must list what it inserts, in this format
/// (omit empty rows):
///
/// ```text
/// **Inserts**
/// - resource: <names or "none">
/// - system:   <names + slot, or "none">
/// - view:     <names + priority, or "none">
/// - entity:   <markers + spawn timing, or "none">
/// - hooks:    <`on_event` / `pre_render` / `post_render` / lifecycle hooks, or "none">
/// ```
///
/// Users reading `add_plugin(...)` can then tell what changes in their
/// `World` without reading the plugin source. Existing built-in plugins
/// (`PerfReportPlugin`, `FpsSummaryPlugin`, `StdInstantClockPlugin`,
/// `InputFeedbackPlugin`) follow this contract; user-defined plugins are
/// expected to as well.
pub trait Plugin<B, F>
where
    B: Surface,
    F: RendererFactory<B>,
{
    fn build(&mut self, app: &mut App<B, F>);

    /// Runs once after every registered plugin's `build` finishes, before
    /// the first frame ticks. Use this for cross-plugin coordination that
    /// can't safely run inside `build` (where later plugins haven't
    /// installed their resources yet).
    fn on_start(&mut self, _world: &mut World) {}

    /// Runs on every non-suspended frame tick before scheduled systems execute,
    /// including apps that have not mounted a UI root.
    fn on_tick(&mut self, _world: &mut World) {}

    fn pre_render(&mut self, _world: &mut World) {}

    /// `render_nanos` covers layout and rendering, excluding flush and previous-coverage seeding. `None` means timing was not requested or a valid clock was unavailable. This hook runs even when timing is disabled.
    fn post_render(&mut self, _world: &mut World, _render_nanos: Option<u64>) {}

    /// Receives the closed outer operation before report output and host pacing. Enabled by timing reporter plugins or `App::request_timings`; business post-render hooks retain their original ordering. The sample includes any instrumentation inside the operation.
    fn on_timing(&mut self, _world: &mut World, _sample: &crate::ecs::TimingSample<'_>) {}

    /// Inspect input before widgets and App fallback. Returning true consumes user input. Lifecycle requests still reach every plugin and retain cancellation and state-transition handling.
    fn on_event(&mut self, _world: &mut World, _event: &InputEvent) -> bool {
        false
    }

    /// Runs for an explicit host interaction that is not dispatched to a
    /// widget tree, such as a browser shell control. Plugins may use this to
    /// satisfy platform activation requirements without fabricating input.
    fn on_host_interaction(&mut self, _world: &mut World) {}

    /// `App::suspend` calls this after flipping `is_suspended` to true. The
    /// suspend itself stops further `tick` work; plugins typically use the
    /// hook to flush state, release timers, or persist to storage.
    fn on_suspend(&mut self, _world: &mut World) {}

    /// Counterpart to `on_suspend`; runs when `App::resume` flips `is_suspended`
    /// back to false, before the next tick.
    fn on_resume(&mut self, _world: &mut World) {}

    /// Runs after reconstructible framework caches are released in response
    /// to a native memory warning.
    fn on_memory_warning(&mut self, _world: &mut World) {}

    fn on_quit(&mut self, _world: &mut World) {}

    fn name(&self) -> &'static str {
        core::any::type_name::<Self>()
    }
}

impl<B, F, G> Plugin<B, F> for G
where
    B: Surface,
    F: RendererFactory<B>,
    G: FnMut(&mut App<B, F>) + 'static,
{
    fn build(&mut self, app: &mut App<B, F>) {
        (self)(app)
    }
}
