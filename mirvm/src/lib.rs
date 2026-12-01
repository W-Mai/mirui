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
pub mod error;
pub mod exec;
pub mod format;
#[cfg(feature = "std")]
pub mod hot_reload;
pub mod linker;
pub mod model;
pub mod package;
pub mod resources;
pub mod runtime;
pub mod val;

pub use error::{VerifyError, VmError};
pub use format::{
    BlueprintOp, CapabilityMask, FormatPart, FunctionFlags, Inst, ModelFieldSchema, ModelSchema,
    ModuleBuilder, ModuleView, Op, VerifyLimits, append_bundle_assets, verify_module,
};
pub use linker::{HostComposeBridge, HostModelBridge, ModuleRegistry};
pub use model::{DynamicModelSlot, ModelSlotId};
pub use package::{InspectReport, ModulePackage, PackageError, inspect_mirx, inspect_mrvm};
pub use resources::{
    ComposeTarget, MirxModule, MirxModuleBytes, MirxModuleLoader, ModuleMeta,
    ModuleResourcesPlugin, ModuleSyncEvent, MountSpec, SourceMirxModuleLoader, mount,
};
pub use runtime::{FnId, MirvmAppExt, ModuleId, MountId, VmRuntime};
pub use val::{IntoVal, ScratchBuf, TempArena, TempKind, TempValue, Val, ValTag};
