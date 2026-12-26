mod composition;
#[cfg(feature = "std")]
mod runtime;
mod view;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/custom_view/tests.rs"]
mod tests;

pub use composition::build_widgets;
#[cfg(feature = "std")]
pub use runtime::setup_app;
pub use view::corner_reticle_render::view as reticle_view;
pub use view::diamond_render::view as diamond_view;
pub use view::{CornerReticle, Diamond, PALETTE};

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 200);
