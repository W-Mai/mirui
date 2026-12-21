mod composition;
mod render;
mod runtime;
mod state;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/life/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use composition::setup_app;
pub use render::life_render::view as life_view;
pub use runtime::life_step_system;
pub use state::LifeBoard;

pub(super) use runtime::dims_from_px;
#[cfg(feature = "std")]
pub(super) use runtime::install_runtime;
pub(super) use state::seeded_board;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(640, 640);
