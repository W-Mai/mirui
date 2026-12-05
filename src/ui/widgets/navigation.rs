#![doc = include_str!("../../../docs/navigation.md")]

pub(crate) mod mount;
mod path;
pub(crate) mod stack;
pub(crate) mod transition;

pub use path::{NavigationError, NavigationPath};
pub use stack::{CreatePage, NavigationStack, set_stack_transition, view};
pub use transition::{PageDirection, PageTransition};
