use super::*;
use crate::render::texture::ColorFormat;
use crate::surface::FramebufferAccess;
use crate::surface::framebuf::FramebufSurface;

#[compose]
fn fixture(logo: bool) -> Entity {
    if logo {
        ui! {
                        View (
        style: StylePreset::FILL,
        bg_color: ColorToken::Surface
        ) [
                            MiruiLogo,
                        ]
                    }
    } else {
        ui! {
                        View (
        style: StylePreset::FILL,
        bg_color: ColorToken::Surface
        ) [
                            MiruiMark,
                        ]
                    }
    }
}

fn render(width: u16, height: u16, logo: bool, dark: bool) -> alloc::vec::Vec<u8> {
    let flush: fn(&[u8], PhysicalRect) = |_, _| {};
    let backend = FramebufSurface::builder(width, height, flush)
        .format(ColorFormat::RGBA8888)
        .build();
    let mut app = App::new(backend);
    install(&mut app);
    crate::gallery::showcase_theme::install(&mut app);
    if !dark {
        app.set_theme(crate::gallery::showcase_theme::LIGHT_ID)
            .unwrap();
    }
    let root = app.spawn_root().id();
    app.compose(root, fixture(logo));
    app.set_root(root);
    app.render().unwrap();
    app.backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec()
}

fn count(pixels: &[u8], color: Color) -> usize {
    pixels
        .chunks_exact(4)
        .filter(|p| {
            p[0].abs_diff(color.r) < 6 && p[1].abs_diff(color.g) < 6 && p[2].abs_diff(color.b) < 6
        })
        .count()
}

#[test]
fn mark_uses_the_published_ink_and_iris_on_both_surfaces() {
    let dark = render(60, 60, false, true);
    assert!(count(&dark, Color::rgb(238, 240, 244)) > 200);
    assert!(count(&dark, Color::rgb(229, 83, 59)) > 30);
    let light = render(60, 60, false, false);
    assert!(count(&light, Color::rgb(57, 66, 76)) > 200);
    assert!(count(&light, Color::rgb(207, 67, 43)) > 30);
}

#[test]
fn logo_draws_both_letter_dots_inside_its_box() {
    let pixels = render(176, 60, true, true);
    assert!(count(&pixels, Color::rgb(111, 130, 255)) > 20, "ui dot");
    assert!(
        count(&pixels, Color::rgb(229, 83, 59)) > 60,
        "iris and see dot"
    );
    assert!(
        count(&pixels, Color::rgb(238, 240, 244)) > 1_000,
        "mark and wordmark"
    );
}
