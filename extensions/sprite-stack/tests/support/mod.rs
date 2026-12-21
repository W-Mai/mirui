#![allow(dead_code)]

use mirui::app::{App, AppConfig, HeadlessFlush};
use mirui::core::cache::Handle;
use mirui::surface::framebuf::FramebufSurface;
use mirui_sprite_stack::{SpriteStackAsset, format::StackDescriptor, view};
use mirx::Document;
use mirx::document::EncodeOptions;
use mirx::image::{
    AtlasMap, ColorDescription, RawImageAsset, Region, SampleLayout, SurfaceDescriptor,
};

pub type StackApp = App<FramebufSurface<HeadlessFlush>>;

/// Build a 2-layer 2x2 RGBA8888 sprite stack stored in a 4x2 MIRX atlas.
pub fn rgba_2x2_stack_asset(colors: [[u8; 4]; 8]) -> Handle<SpriteStackAsset> {
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let planes = [colors.as_flattened()];
    let atlas = RawImageAsset::new(surface, &planes);
    let mut file = Document::new();
    let image = file.push_image(&atlas).unwrap();
    file.set_primary(image).unwrap();
    let regions = [
        Region::new(2, 0, 2, 2).unwrap(),
        Region::new(0, 0, 2, 2).unwrap(),
    ];
    let stack = StackDescriptor::new(
        (2, 2),
        [256, 256],
        256,
        AtlasMap::new(4, 2, &regions).unwrap(),
    )
    .unwrap();
    file.push_extension(stack.extension()).unwrap();
    let bytes = file.encode(&EncodeOptions::new()).unwrap();
    Handle::new(SpriteStackAsset::from_mirx(bytes).unwrap())
}

/// Build a headless [`App`] with the sprite-stack view registered and the given
/// offscreen pool budget.
pub fn headless_stack_app(width: u16, height: u16, offscreen_budget: usize) -> StackApp {
    let mut app = App::builder(FramebufSurface::headless(width, height))
        .config(AppConfig::default().offscreen_pool_budget(offscreen_budget))
        .build();
    app.with_widget(view());
    app
}
