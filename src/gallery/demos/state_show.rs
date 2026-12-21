extern crate alloc;

mod composition;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/state_show/tests.rs"]
mod tests;

pub use composition::build_widgets;
#[cfg(feature = "std")]
pub use composition::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(320, 320);
