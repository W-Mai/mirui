use mirui::{app::App, render::texture::Texture};
use mirui_continuum::math::fxi;
use mirui_continuum::{StyleId, WorldId, setup_app, setup_compact_app};

fn dump_texture(tex: &Texture<'_>, name: &str) {
    let dir = std::path::Path::new("/Users/xtu/w-mai/mirui/.local/screenshots/continuum");
    std::fs::create_dir_all(dir).unwrap();
    let file = std::fs::File::create(dir.join(name)).unwrap();
    let pixels = tex.read_pixels().unwrap();
    let mut enc = png::Encoder::new(file, u32::from(tex.width()), u32::from(tex.height()));
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(pixels.bytes()).unwrap();
}

#[test]
fn desktop_banner_and_compact_apps_render_full_frames_headlessly() {
    // 1. Desktop widescreen app with CAD longitudinal profile & radar overlay
    let mut app = App::headless(960, 540);
    app.with_default_widgets().with_default_systems();
    let root = app.spawn_root().id();
    let model = setup_app(&mut app, root);
    for _ in 0..20 {
        model.advance(32);
        assert!(!app.tick());
    }
    let tex = app.snapshot().unwrap().unwrap();
    assert!(model.hud().station_m > 0);
    if std::env::var_os("MIRUI_DUMP_APP").is_some() {
        dump_texture(&tex, "app-desktop-alpine.png");
    }

    // 2. Switch to Qianjiang (浅绛) + City (with red seal & CAD profile)!
    model.jump_to_world(WorldId::City);
    model.select_style(StyleId::Qianjiang);
    for _ in 0..45 {
        model.advance(32);
        assert!(!app.tick());
    }
    let tex_city = app.snapshot().unwrap().unwrap();
    if std::env::var_os("MIRUI_DUMP_APP").is_some() {
        dump_texture(&tex_city, "app-desktop-city-qianjiang.png");
    }

    // 3. Switch to Ink + Blueprint Split Curtain + Surveyor Live Route Pin in Alpine!
    model.jump_to_world(WorldId::Alpine);
    model.select_style(StyleId::Ink);
    model.toggle_split_curtain();
    model.place_surveyor_pin(fxi(55), fxi(380), false);
    for _ in 0..45 {
        model.advance(32);
        assert!(!app.tick());
    }
    let tex_surv = app.snapshot().unwrap().unwrap();
    if std::env::var_os("MIRUI_DUMP_APP").is_some() {
        dump_texture(&tex_surv, "app-desktop-surveyor-split.png");
    }

    // 4. Ultra-wide Desk Banner (`720 × 200`, auto SideScroll《千里江山图》wallpaper mode!)
    let mut banner_app = App::headless(720, 200);
    banner_app.with_default_widgets().with_default_systems();
    let b_root = banner_app.spawn_root().id();
    let b_model = setup_app(&mut banner_app, b_root);
    b_model.select_style(StyleId::Qianjiang);
    b_model.toggle_wallpaper();
    for _ in 0..45 {
        b_model.advance(32);
        assert!(!banner_app.tick());
    }
    let tex_banner = banner_app.snapshot().unwrap().unwrap();
    if std::env::var_os("MIRUI_DUMP_APP").is_some() {
        dump_texture(&tex_banner, "app-ultrawide-scroll.png");
    }

    // 5. Compact 128×128 Embedded Desk Toy (`ViewportOutput::Bounded`)
    let mut compact_app = App::headless(128, 128);
    compact_app.with_default_widgets().with_default_systems();
    let c_root = compact_app.spawn_root().id();
    let c_model = setup_compact_app(&mut compact_app, c_root);
    c_model.jump_to_world(WorldId::Coast);
    for _ in 0..20 {
        c_model.advance(32);
        assert!(!compact_app.tick());
    }
    let tex_compact = compact_app.snapshot().unwrap().unwrap();
    if std::env::var_os("MIRUI_DUMP_APP").is_some() {
        dump_texture(&tex_compact, "app-compact-128.png");
    }
}
