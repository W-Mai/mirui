extern crate alloc;

mod composition;
mod motion;
mod runtime;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/effect_glass/tests.rs"]
mod tests;

pub use composition::build_widgets;
pub use motion::{GaussRadius, GlassX};
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEFAULT_VIEW: (u16, u16) = (128, 128);

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(128, 128);

pub fn app_builder<B: crate::surface::Surface>(surface: B) -> crate::app::AppBuilder<B> {
    crate::app::App::builder(surface)
        .config(crate::app::AppConfig::default().offscreen_pool_budget(8 * 1024))
}
