extern crate alloc;

mod binding;
mod composition;
mod runtime;
mod state;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/widgets/tests.rs"]
mod tests;

pub use binding::slider_to_progress_system;
pub use composition::build_widgets;
#[cfg(feature = "std")]
pub use runtime::setup_app;
pub use runtime::{build_sim_timeline, install};
pub use state::{ACCENT, custom_theme, dark_with_accent, light_with_accent};

pub const DEFAULT_VIEW: (u16, u16) = (512, 512);

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(512, 512);

pub fn app_builder<B: crate::surface::Surface>(surface: B) -> crate::app::AppBuilder<B> {
    crate::app::App::builder(surface)
        .config(crate::app::AppConfig::default().offscreen_pool_budget(512 * 1024))
}
