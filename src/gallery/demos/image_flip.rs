extern crate alloc;

use super::PROJECTIVE_SPIN_PHASE;

mod composition;
mod motion;
#[cfg(feature = "std")]
mod runtime;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/image_flip/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use motion::{Spinner, spin_system};
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 320);
