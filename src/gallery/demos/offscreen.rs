extern crate alloc;

mod composition;
#[cfg(feature = "std")]
mod runtime;
mod state;
mod systems;
#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/offscreen/tests.rs"]
mod tests;

pub use composition::build_widgets;
#[cfg(feature = "std")]
pub use runtime::setup_app;
pub use state::{DEFAULT_VIEW, FpsReadout, ModeToggle, PanelTarget};
pub use systems::{force_dirty_system, fps_readout_system, mode_toggle_system};

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(360, 360);

pub fn app_builder<B: crate::surface::Surface>(surface: B) -> crate::app::AppBuilder<B> {
    crate::app::App::builder(surface)
        .config(crate::app::AppConfig::default().offscreen_pool_budget(512 * 1024))
}
