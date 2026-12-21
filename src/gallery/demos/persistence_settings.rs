mod composition;
mod model;
#[cfg(feature = "std")]
mod runtime;
#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/persistence_settings/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use model::{SettingsModel, SettingsModelDerivedSnapshot, SettingsModelHandle};
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(320, 320);
