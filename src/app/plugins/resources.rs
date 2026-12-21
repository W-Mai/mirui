use crate::app::plugin::{Plugin, PluginContext};
use crate::core::cache::HasSize;
use crate::core::resource::{
    AssetCacheConfig, AssetError, AssetProvider, AssetSources, HasProbe, ResourceManager,
    SourceBinding,
};
use crate::ecs::World;
use alloc::{boxed::Box, rc::Rc, vec::Vec};
use core::task::{Context, Waker};

/// The owning event loop's notification. Completion threads never access the World.
pub(crate) struct ResourceHostWake(pub Waker);

type Registration = Box<dyn FnOnce(&mut AssetSources) -> Result<(), AssetError>>;

/// Installs named byte providers with shared bounded read storage.
///
/// **Inserts**
/// - resource: byte-source registry when providers are configured
/// - system:   retires submitted reads on the owning thread, including without a UI root
/// - view:     none
/// - entity:   none
/// - hooks:    `build`
pub struct ResourcePlugin {
    config: AssetCacheConfig,
    providers: Vec<Registration>,
}
impl Default for ResourcePlugin {
    fn default() -> Self {
        Self::new()
    }
}
impl ResourcePlugin {
    pub fn new() -> Self {
        Self {
            config: AssetCacheConfig::new(),
            providers: Vec::new(),
        }
    }
    pub fn with_cache(mut self, config: AssetCacheConfig) -> Self {
        self.config = config;
        self
    }
    pub fn with_source(mut self, name: &'static str, provider: impl AssetProvider) -> Self {
        self.providers
            .push(Box::new(move |sources| sources.register(name, provider)));
        self
    }

    /// Bind named byte-provider sources installed by [`ResourcePlugin`] to a
    /// [`ResourceManager<T>`] resource inside `world` during `Plugin::on_start`.
    ///
    /// External resource-domain plugins (such as `mirvm::ModuleResourcesPlugin`)
    /// call this helper so they participate in the exact same `AssetProvider`
    /// pipeline as `ImageResourcesPlugin` without exposing internal registries.
    pub fn bind_manager_sources<T: HasSize + HasProbe + 'static>(
        world: &World,
        bindings: Vec<SourceBinding>,
    ) -> Result<(), AssetError> {
        let Some(manager) = world.resource::<ResourceManager<T>>() else {
            return Ok(());
        };
        if bindings.is_empty() && !manager.has_source_bindings() {
            return Ok(());
        }
        let sources = world
            .resource::<Rc<AssetSources>>()
            .expect("source-backed resource plugin requires ResourcePlugin")
            .clone();
        manager.bind_sources(sources, bindings)
    }

    /// Advance pending owner-thread loads on `ResourceManager<T>` using the
    /// host event loop's installed waker when present.
    pub fn poll_manager<T: HasSize + 'static>(world: &World) {
        let Some(manager) = world.resource::<ResourceManager<T>>() else {
            return;
        };
        let parent = world
            .resource::<ResourceHostWake>()
            .map_or(Waker::noop(), |host| &host.0);
        manager.poll_pending(&mut Context::from_waker(parent));
    }
}
impl Plugin for ResourcePlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        if self.providers.is_empty() {
            return;
        }
        assert!(
            app.world.resource::<Rc<AssetSources>>().is_none(),
            "byte providers are already installed"
        );
        let mut sources = AssetSources::new(self.config).expect("invalid byte-source capacity");
        for register in self.providers.drain(..) {
            register(&mut sources).expect("invalid byte-source registration");
        }
        app.world.insert_resource(Rc::new(sources));
        app.add_system(retire_sources::system());
    }
    fn name(&self) -> &'static str {
        "ResourcePlugin"
    }
}

#[crate::system]
fn retire_sources(sources: res!(Rc<AssetSources>), host: res!(optional ResourceHostWake)) {
    let parent = host.as_ref().map_or(Waker::noop(), |host| &host.0);
    sources.poll_pending(&mut Context::from_waker(parent));
}

#[cfg(all(test, feature = "std"))]
#[path = "../../../tests/unit/app/plugins/resources.rs"]
mod tests;
