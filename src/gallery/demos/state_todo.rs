extern crate alloc;

mod composition;
mod model;
#[cfg(feature = "std")]
mod runtime;
#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/state_todo/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use model::{TodoModel, TodoModelDerivedSnapshot, TodoModelHandle};
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(320, 280);
