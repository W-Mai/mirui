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
mod builtins;
pub mod error;
pub mod exec;
pub(crate) mod fast;
pub mod format;
mod frames;
mod handles;
pub mod heap;
pub mod inspect;
pub mod lang;
pub mod linker;
pub mod model;
mod module_event;
pub mod native;
pub mod num;
pub mod package;
mod paint;
#[cfg(feature = "persistence")]
mod persist;
pub mod reflect;
pub mod resources;
pub mod runtime;
mod scheduled;
pub mod val;
mod world_access;

pub use error::{ReadOnlyWrite, TrapCode, TrapInfo, TrapMessage, VerifyError, VmError};
pub use format::{CapabilityMask, PreviewDesc, VerifyLimits, verify_module};
pub use linker::ModuleRegistry;
pub use model::ModelSlotId;
pub use module_event::ModuleNotification;
pub use native::profile::NativeProfile;
pub use package::{
    BundleAudio, BundleFont, BundleFrames, BundleImage, BundleVector, InspectReport, ModulePackage,
    PackageError, inspect_mirx, inspect_mrvm,
};
pub use paint::{MAX_PAINT_ARGS, PaintVm, VmPaintHost};
pub use resources::{
    ComposeTarget, Module, ModuleLoader, ModuleMeta, ModuleResourcesPlugin, ModuleSyncEvent,
    MountSpec, PreviewSummary, SourceModuleLoader, mount, try_mount,
};
pub use runtime::{
    FnId, MirvmAppExt, ModelFieldSnapshot, ModelSlotSnapshot, ModuleId, MountId,
    VmComponentFieldSnapshot, VmEntityComponentSnapshot, VmLimits, VmRuntime,
};
pub use scheduled::{InstallSpec, ModuleHandle, PendingModule};
pub use val::{IntoVal, Val};
pub use world_access::{Access, PaintLoan, WorldAccess};
