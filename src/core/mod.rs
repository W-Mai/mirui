//! Cross-cutting infrastructure shared by render, ui, app, and platform.
//!
//! `cache` is the generic LRU framework. `resource` builds on it for
//! token-keyed asset management. `reactive` is the Signal / Computed
//! / Effect runtime. `perf` records trace spans. `timer` declares
//! time-driven components.

pub mod bounded_vec;
pub use bounded_vec::BoundedVec;
pub mod cache;
pub mod history;
pub mod i18n;
pub mod log;
pub mod model;
pub mod perf;
#[cfg(feature = "persistence")]
pub mod persistence;
pub mod reactive;
pub mod resource;
pub(crate) mod sort;
pub mod storage;
#[doc(hidden)]
pub mod threading;
pub mod time;
pub mod timer;
