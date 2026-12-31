//! Declarative, aspect-ratio-preserving, pixel-art-aware asset inspection
//! viewport ([`AssetViewport`]) and shareable camera ([`SharedCanvasCamera`]).
//!
//! Install [`AssetViewportPlugin`] on your `mirui::App` (`app.add_plugin(AssetViewportPlugin)`),
//! then author [`AssetViewport`] widgets declaratively via `ui! { AssetViewport (...) }`
//! or `UiScope::spawn(AssetViewport::new()...)`.
//!
//! Damage isolation (`O(damage)` pan, zoom, hover cell, pixel highlight pulse,
//! and 1:1 corner loupe updates) is handled natively by `mirui`'s
//! `Position::Absolute` child composition and `PaintedCoverage` rather than
//! hand-rolled dirty-rect tracking.
//!
//! All camera math, coordinate projection, and checker tile caching are
//! `no_std + alloc` compatible and allocate zero heap memory on steady-state
//! frames.

#![no_std]

extern crate alloc;

mod backdrop;
mod camera;
mod layers;
mod projection;
mod sync;
mod viewport;

pub use backdrop::{
    AssetBackdrop, AssetViewportPalette, CHECKER_CELL_PX, CHECKER_TILE_CELLS, CHECKER_TILE_PX,
    CachedCheckerTile, draw_backdrop, draw_pixel_grid,
};
pub use camera::{CanvasCameraSnapshot, SharedCanvasCamera};
pub use layers::{
    AssetBackdropView, AssetHighlightView, AssetSpriteView, HIGHLIGHT_HALO_PAD, SPRITE_HALO_BOTTOM,
    SPRITE_HALO_LEFT, SPRITE_HALO_RIGHT, SPRITE_HALO_TOP, backdrop_view, highlight_view,
    sprite_view,
};
pub use projection::{
    AssetPixelSample, AssetZoom, DOUBLE_CLICK_MAX_DELTA, DOUBLE_CLICK_WINDOW_MS,
    HIGHLIGHT_PULSE_PERIOD_MS, HOVER_OUTLINE_MIN_SCALE, HighlightPixel, MAX_ZOOM_SCALE,
    MIN_FIT_SCALE, MIN_ZOOM_SCALE, PIXEL_GRID_MIN_SCALE, ViewportProjection, WheelBehavior,
    ZOOM_STEPS, compute_contain_rect, compute_contain_rect_padded, compute_loupe_origin,
    compute_sprite_bounds, default_viewport_padding, sample_texture, sample_texture_clamped,
    sample_texture_rgba,
};
pub use viewport::{AssetViewport, AssetViewportPlugin, AssetViewportSource, view};

#[cfg(test)]
#[path = "../tests/unit/asset_viewport.rs"]
mod tests;
