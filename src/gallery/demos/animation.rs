extern crate alloc;

mod composition;
mod motion;
mod runtime;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/animation/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use motion::AnimateX;
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(320, 180);
