extern crate alloc;

mod animation;
mod composition;
mod runtime;
mod state;
mod style;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/offscreen_modal/tests.rs"]
mod tests;

pub use animation::{fps_readout_system, modal_slide_system, mode_toggle_system};
pub use composition::build_widgets;
#[cfg(feature = "std")]
pub use runtime::setup_app;
pub use state::{DEFAULT_VIEW, FpsReadout, ModalAnim, ModeToggle};

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(360, 360);

/// The 200 × 280 RGBA modal needs 224,000 bytes for a single output.
pub fn app_builder<B: crate::surface::Surface>(surface: B) -> crate::app::AppBuilder<B> {
    crate::app::App::builder(surface)
        .config(crate::app::AppConfig::default().offscreen_pool_budget(256 * 1024))
}
