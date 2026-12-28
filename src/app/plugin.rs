use super::{DefaultSystems, Setup, timing};
use crate::ecs::{Entity, System, SystemScheduler, World};
use crate::input::event::input::InputEvent;
use crate::types::Viewport;
use crate::ui::view::View;

/// Backend-independent registration handle passed to [`Plugin::build`].
///
/// Gives plugins access to [`World`], systems, widgets, viewport metadata, and
/// timing controls without parameterizing `Plugin` over `Surface` or
/// `RendererFactory`.
pub struct PluginContext<'a> {
    pub world: &'a mut World,
    systems: &'a mut SystemScheduler,
    defaults: &'a mut DefaultSystems,
    timing: &'a mut timing::OperationTiming,
    viewport: Viewport,
}

impl<'a> PluginContext<'a> {
    pub(super) fn new(
        world: &'a mut World,
        systems: &'a mut SystemScheduler,
        defaults: &'a mut DefaultSystems,
        timing: &'a mut timing::OperationTiming,
        viewport: Viewport,
    ) -> Self {
        Self {
            world,
            systems,
            defaults,
            timing,
            viewport,
        }
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn add_resource<T: 'static>(&mut self, resource: T) -> &mut Self {
        self.world.insert_resource(resource);
        self
    }

    /// Prepare an independent or host-singleton [`Model`][crate::core::model::Model]
    /// during plugin installation. Call `.finish()` to register it and obtain its handle.
    pub fn add_model<M: crate::core::model::Model>(
        &mut self,
        value: M,
    ) -> super::ModelBuilder<'_, M> {
        super::ModelBuilder::new(self.world, value)
    }

    /// Returns the host singleton handle for `M`, if registered.
    pub fn singleton_model<M: crate::core::model::Model>(&self) -> Option<M::Handle> {
        self.world
            .resource::<crate::core::model::HostSingletonModel<M>>()
            .map(|entry| entry.handle().clone())
    }

    pub fn add_system(&mut self, system: System) -> &mut Self {
        let mut setup = Setup {
            world: self.world,
            systems: self.systems,
            defaults: self.defaults,
        };
        setup.add_system(system);
        self
    }

    pub fn add_timer(&mut self, timer: crate::core::timer::Timer) -> Entity {
        let mut setup = Setup {
            world: self.world,
            systems: self.systems,
            defaults: self.defaults,
        };
        setup.add_timer(timer)
    }

    pub fn with_widget<S>(&mut self, view: View<S>) -> &mut Self
    where
        S: IntoIterator,
        S::Item: Into<System>,
    {
        let mut setup = Setup {
            world: self.world,
            systems: self.systems,
            defaults: self.defaults,
        };
        setup.with_widget(view);
        self
    }

    pub fn with_widgets<S>(&mut self, views: impl IntoIterator<Item = View<S>>) -> &mut Self
    where
        S: IntoIterator,
        S::Item: Into<System>,
    {
        let mut setup = Setup {
            world: self.world,
            systems: self.systems,
            defaults: self.defaults,
        };
        setup.with_widgets(views);
        self
    }

    pub fn with_style_sheet(&mut self, sheet: crate::ui::StyleSheet) -> &mut Self {
        let mut setup = Setup {
            world: self.world,
            systems: self.systems,
            defaults: self.defaults,
        };
        setup.with_style_sheet(sheet);
        self
    }

    pub fn set_fonts(&mut self, fonts: crate::render::font::FontManager) -> &mut Self {
        self.world.insert_resource(fonts);
        self
    }

    pub fn request_timings(&mut self, requested: bool) -> &mut Self {
        self.timing.request_timings(self.world, requested);
        self
    }

    pub(crate) fn enable_timing_reports(&mut self) {
        self.timing.report = true;
    }

    pub(crate) fn enable_cpu_timing(&mut self) {
        self.timing.enable_cpu();
    }

    #[cfg(feature = "audio")]
    pub fn audio(&self) -> Option<crate::audio::AudioHandle> {
        self.world.resource::<crate::audio::AudioHandle>().cloned()
    }
}

/// Extend `App` with cross-cutting behaviour — stats, custom clock, logging,
/// hotkeys — without forking the run loop. `build` runs once at registration;
/// the other methods are called by `App` at the matching point in the frame
/// schedule. Any `FnMut(&mut PluginContext<'_>)` is also a plugin via the blanket impl.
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
/// (`PerfReportPlugin`, `FpsSummaryPlugin`, `InputFeedbackPlugin`) follow
/// this contract; user-defined plugins are expected to as well.
pub trait Plugin {
    fn build(&mut self, app: &mut PluginContext<'_>);

    /// Runs once after every registered plugin's `build` finishes, before
    /// the first frame ticks. Use this for cross-plugin coordination that
    /// can't safely run inside `build` (where later plugins haven't
    /// installed their resources yet).
    fn on_start(&mut self, _world: &mut World) {}

    /// Runs on every non-suspended frame tick before scheduled systems execute,
    /// including apps that have not mounted a UI root.
    fn on_tick(&mut self, _world: &mut World) {}

    fn pre_render(&mut self, _world: &mut World) {}

    /// `render_ns` covers layout and rendering, excluding flush and previous-coverage seeding. `None` means timing was not requested or a valid clock was unavailable. This hook runs even when timing is disabled.
    fn post_render(&mut self, _world: &mut World, _render_ns: Option<u64>) {}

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

    /// Runs whenever [`crate::app::App`] transitions between [`crate::app::power::PowerLevel`] states.
    ///
    /// Defaults to delegating entering `Standby`/`DeepSleep` to [`Self::on_suspend`]
    /// and leaving `Standby`/`DeepSleep` to [`Self::on_resume`].
    fn on_power_level(
        &mut self,
        world: &mut World,
        old: crate::app::power::PowerLevel,
        new: crate::app::power::PowerLevel,
    ) {
        if !old.is_suspended() && new.is_suspended() {
            self.on_suspend(world);
        } else if old.is_suspended() && !new.is_suspended() {
            self.on_resume(world);
        }
    }

    /// Runs after reconstructible framework caches are released in response
    /// to a native memory warning.
    fn on_memory_warning(&mut self, _world: &mut World) {}

    fn on_quit(&mut self, _world: &mut World) {}

    fn name(&self) -> &'static str {
        core::any::type_name::<Self>()
    }
}

impl<G> Plugin for G
where
    G: FnMut(&mut PluginContext<'_>) + 'static,
{
    fn build(&mut self, app: &mut PluginContext<'_>) {
        (self)(app)
    }
}
