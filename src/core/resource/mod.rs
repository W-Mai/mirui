//! Generic resource manager. Token-string identification, [`core::cell::RefCell`]
//! interior mutability for shared [`World`](crate::ecs::World) access from render code, and an
//! optional probe sidecar gated on [`HasProbe`].

extern crate alloc;

mod assets;
#[cfg(test)]
#[path = "../../../tests/unit/core/resource/async_tests.rs"]
mod async_tests;
mod blocks;
mod bytes;
mod future;
mod handle;
mod invocation;
mod load_context;
mod loader;
mod manager;
mod manager_inner;
mod probe;
mod source;
mod source_loader;
mod source_read;
pub(crate) mod wake;

pub(crate) use assets::AssetSources;
pub use assets::{AssetCacheConfig, AssetSource};
pub use bytes::SharedBytes;
pub use handle::ResourceHandle;
pub(crate) use load_context::LoadBudget;
pub use load_context::LoadContext;
pub use loader::{FormatMatch, LoadError, LoadInput, Loader, ProbeLoader};
pub use manager::{ResourceLayer, ResourceManager};
pub use probe::HasProbe;
pub use source::{
    AssetBuffer, AssetError, AssetProvider, AssetReader, ReadComplete, ReadPosition, ReadProgress,
    SourceAccess, SourceConsistency, SourceInfo,
};
pub use source_loader::{BoundLoader, SourceBinding};

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/tests.rs"]
mod tests;
