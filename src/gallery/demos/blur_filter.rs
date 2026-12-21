#![allow(clippy::needless_update)]

mod composition;
mod render;
#[cfg(feature = "std")]
mod runtime;
mod scene;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/blur_filter/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use render::{BlurFilter, blur_filter_view};
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(480, 300);
