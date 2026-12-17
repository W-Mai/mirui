#![allow(rustdoc::invalid_html_tags)]
#![doc = include_str!("../../../docs/en/navigation.md")]

pub(crate) mod mount;
pub(crate) mod path;
pub(crate) mod stack;
pub(crate) mod transition;

pub use path::{NavigationError, NavigationPath};
pub use stack::{
    CreatePage, NavigationStack, insert_navigation_stack, set_stack_path, set_stack_transition,
    view,
};
pub use transition::{PageDirection, PageTransition};
