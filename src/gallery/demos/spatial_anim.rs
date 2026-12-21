extern crate alloc;

mod composition;
mod motion;
mod runtime;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/spatial_anim/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use motion::{AnimateTweenY, SpringBall, spring_system};
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(400, 300);
