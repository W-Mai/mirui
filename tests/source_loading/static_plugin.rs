use mirui::app::{App, plugins::ImageResourcesPlugin};
use mirui::core::resource::{HasProbe, ResourceManager};
use mirui::render::texture::{ColorFormat, Texture};
use std::borrow::Cow;

#[test]
fn static_and_bundle() {
    let mut app = App::headless(8, 8);
    app.add_plugin(ImageResourcesPlugin::default().with_static(
        "red",
        Texture::from_static(&[255, 0, 0, 255], 1, 1, ColorFormat::RGBA8888).unwrap(),
    ));
    app.tick();
    let images = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    assert_eq!(images.resolve("thumbs_up").width(), 16);
    assert!(images.probe("thumbs_up").is_some());
    assert_eq!(images.resolve("red").width(), 1);
}
#[test]
fn empty_and_mirx() {
    let file = mirx::Document::new_flat(mirx::image::FlatImageAsset::new(
        2,
        1,
        mirx::image::ColorFormat::RGB565,
        4,
        Cow::Borrowed(&[0xaa, 0xbb, 0xcc, 0xdd]),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();
    let mut app = App::headless(8, 8);
    app.add_plugin(
        ImageResourcesPlugin::empty()
            .with_mirx("two", file)
            .expect("valid flat MIRX"),
    );
    app.tick();
    let images = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    assert!(images.probe("thumbs_up").is_none());
    assert_eq!(images.resolve("two").extract_meta().width, 2);
    assert_eq!(images.probe("two").unwrap().format, ColorFormat::RGB565);
}
