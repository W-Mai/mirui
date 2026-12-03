//! Zero-allocation `#![no_std]` bytecode virtual machine for mirui dynamic modules.
//!
//! All runtime state lives inside a per-[`mirui::ecs::World`] [`VmRuntime`] resource
//! with zero global static state, supporting multiple isolated [`mirui::app::App`]
//! instances in parallel.

#![no_std]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

#[cfg(feature = "builtins")]
pub mod builtins;
#[doc(hidden)]
pub mod ecs_bridge;
pub mod error;
pub mod exec;
pub mod format;
mod frames;
pub mod linker;
pub mod model;
pub mod package;
pub mod resources;
pub mod runtime;
mod scheduled;
mod style_class;
pub mod val;

pub use error::{VerifyError, VmError};
pub use format::{CapabilityMask, VerifyLimits, verify_module};
pub use linker::{HostComposeBridge, HostFnBridge, HostModelBridge, ModuleRegistry};
pub use model::ModelSlotId;
pub use package::{
    BundleFont, BundleFrames, BundleImage, BundleVector, InspectReport, ModulePackage,
    PackageError, inspect_mirx, inspect_mrvm,
};
pub use resources::{
    ComposeTarget, Module, ModuleBytes, ModuleLoader, ModuleMeta, ModuleResourcesPlugin,
    ModuleSyncEvent, MountSpec, SourceModuleLoader, mount, try_mount,
};
pub use runtime::{
    FnId, MirvmAppExt, ModuleId, MountId, VmComponentIndex, VmComponentInstance, VmFieldStorage,
    VmLocalComponents, VmRuntime,
};
pub use scheduled::{InstallSpec, PendingSystem, PendingTimer, SystemExtractSpec};
pub use val::{IntoVal, Val};
