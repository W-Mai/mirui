extern crate alloc;

mod animation;
mod composition;
mod runtime;
mod style;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/effect_panels/tests.rs"]
mod tests;

pub use animation::{BlurPan, ColorFlash, GlowPulse, ShadowOffset, animate_color_flash};
pub use composition::build_widgets;
#[cfg(feature = "std")]
pub use runtime::setup_app;

pub const DEFAULT_VIEW: (u16, u16) = (360, 560);

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(360, 560);

pub fn app_builder<B: crate::surface::Surface>(surface: B) -> crate::app::AppBuilder<B> {
    crate::app::App::builder(surface)
        .config(crate::app::AppConfig::default().offscreen_pool_budget(1024 * 1024))
}
