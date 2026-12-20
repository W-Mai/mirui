//! Curated MIRX decode options, hardware layout primitives, and alignment macros.
//!
//! Application and MCU authors can import MIRX configuration and zero-allocation
//! planning primitives from this module without adding `mirx` as a direct dependency.

pub use crate::render::texture::MirxDecodeOptions;
pub use ::mirx::aligned_bytes;
pub use ::mirx::image::{
    BufferRequirements, CacheSync, DecodeExecution, DecodeRequest, MemoryPlacement, Region,
    SurfaceMemoryPlan, SurfaceRequirements, UnitGroup,
};
pub use ::mirx::include_mirx;
pub use ::mirx::reader::PayloadLimits;
pub use ::mirx::types::ByteAlignment;

/// Target-appropriate default payload limits for `mirui` asset entrypoints.
///
/// Desktop/host (`std`) builds default to [`PayloadLimits::HOST`]; `no_std`
/// firmware builds default to [`PayloadLimits::EMBEDDED`].
#[cfg(feature = "std")]
pub(crate) const fn default_payload_limits() -> PayloadLimits {
    PayloadLimits::HOST
}

/// Target-appropriate default payload limits for `mirui` asset entrypoints.
///
/// Desktop/host (`std`) builds default to [`PayloadLimits::HOST`]; `no_std`
/// firmware builds default to [`PayloadLimits::EMBEDDED`].
#[cfg(not(feature = "std"))]
pub(crate) const fn default_payload_limits() -> PayloadLimits {
    PayloadLimits::EMBEDDED
}
