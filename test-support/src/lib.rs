//! Shared workspace test utilities (`publish = false`).
//!
//! Keeps a strict acyclic dependency graph: core modules have zero dependencies
//! on `mirui` or `mirx`, while optional features such as `mirx-fixtures` are
//! enabled only by crates above `mirx`.

pub mod alloc_track;
pub mod png;
pub mod sync_cells;
pub mod temp;

#[cfg(feature = "mirx-fixtures")]
pub mod mirx_fixtures;

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
