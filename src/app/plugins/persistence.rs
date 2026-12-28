use crate::app::plugin::{Plugin, PluginContext};
use crate::core::persistence::{PersistencePlugin, flush, flush_due};
use crate::core::storage::Storage;
use crate::ecs::World;

impl<S> Plugin for PersistencePlugin<S>
where
    S: Storage + 'static,
{
    fn build(&mut self, app: &mut PluginContext<'_>) {
        self.install(app.world);
    }

    fn post_render(&mut self, world: &mut World, _render_ns: Option<u64>) {
        flush_due(world);
    }

    fn on_suspend(&mut self, world: &mut World) {
        flush(world);
    }

    fn on_power_level(
        &mut self,
        world: &mut World,
        _old: crate::app::power::PowerLevel,
        new: crate::app::power::PowerLevel,
    ) {
        if new.is_suspended() {
            flush(world);
        }
    }

    fn on_quit(&mut self, world: &mut World) {
        flush(world);
    }
}
