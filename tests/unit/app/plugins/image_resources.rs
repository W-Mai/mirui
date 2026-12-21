use super::*;
use crate::core::resource::HasProbe;

fn rebuild_into_manager(plugin: &mut ImageResourcesPlugin) -> ResourceManager<Texture<'static>> {
    // Bypass App::add_plugin to test plugin construction in isolation.
    let manager = ResourceManager::<Texture<'static>>::new(plugin.values_budget, FALLBACK_TEXTURE)
        .with_probes(plugin.probes_budget, FALLBACK_META);
    if plugin.bundle_thumbs_up {
        manager.add_static("thumbs_up", IMG_THUMBS_UP);
    }
    for (token, tex) in plugin.statics.drain(..) {
        manager.add_static(token, tex);
    }
    if let Some(install) = plugin.load_bytes {
        install(plugin, &manager);
    }
    for configure in plugin.loaders.drain(..) {
        configure(&manager);
    }
    manager
}

fn build_flat_rgb565_2x1() -> &'static [u8] {
    let bytes = mirx::Document::new_flat(mirx::image::FlatImageAsset::new(
        2,
        1,
        mirx::image::ColorFormat::RGB565,
        4,
        alloc::borrow::Cow::Borrowed(&[0xAA, 0xBB, 0xCC, 0xDD]),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();
    Box::leak(bytes.into_boxed_slice())
}

#[test]
fn default_bundles_thumbs_up() {
    let mut plugin = ImageResourcesPlugin::default();
    let manager = rebuild_into_manager(&mut plugin);
    let tex = manager.resolve("thumbs_up");
    assert_eq!(tex.width, 16);
    assert_eq!(tex.format, ColorFormat::RGBA8888);
}

#[test]
fn empty_skips_thumbs_up() {
    let mut plugin = ImageResourcesPlugin::empty();
    let manager = rebuild_into_manager(&mut plugin);
    assert_eq!(manager.probe("thumbs_up"), None);
    assert_eq!(manager.resolve("thumbs_up").extract_meta(), FALLBACK_META);
}

#[test]
fn unknown_token_falls_back_to_checkerboard() {
    let mut plugin = ImageResourcesPlugin::default();
    let manager = rebuild_into_manager(&mut plugin);
    let tex = manager.resolve("nope");
    assert_eq!(tex.extract_meta(), FALLBACK_META);
}

#[test]
fn with_static_adds_token() {
    let extra = IMG_THUMBS_UP;
    let mut plugin = ImageResourcesPlugin::default().with_static("alt_logo", extra);
    let manager = rebuild_into_manager(&mut plugin);
    let tex = manager.resolve("alt_logo");
    assert_eq!(tex.width, 16);
}

#[test]
fn with_mirx_seeds_probe_and_value() {
    let bytes = build_flat_rgb565_2x1();
    let mut plugin = ImageResourcesPlugin::default()
        .with_mirx("logo", bytes)
        .unwrap();
    let manager = rebuild_into_manager(&mut plugin);
    assert_eq!(
        manager.probe("logo"),
        Some(TextureMeta {
            width: 2,
            height: 1,
            format: ColorFormat::RGB565,
        })
    );
    assert_eq!(manager.resolve("logo").width, 2);
}

#[test]
fn with_mirx_rejects_invalid_bytes_eagerly() {
    assert!(
        ImageResourcesPlugin::empty()
            .with_mirx("bad", &b"nope"[..])
            .is_err()
    );
}
