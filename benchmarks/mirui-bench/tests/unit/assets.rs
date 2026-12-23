use super::*;
use mirui::render::font::FontProvider;
use mirui::render::font::mirx::MirxFontProvider;
use mirui::render::texture::{ColorFormat, IndexedPalette};

fn parse_section(manifest: &str, target: &str) -> alloc::vec::Vec<char> {
    let mut active = false;
    let mut chars = alloc::vec::Vec::new();
    for raw_line in manifest.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            active = line == target;
            continue;
        }
        if active {
            chars.extend(line.chars());
        }
    }
    chars
}

#[test]
fn bundled_fonts_cover_every_declared_charset_glyph() {
    let ui = MirxFontProvider::from_mirx(UI_COV4_16_MIRX, &PayloadLimits::EMBEDDED)
        .expect("ui cov4 font");
    for ch in parse_section(CHARSET_MANIFEST, "[ui]") {
        assert!(ui.map_char(ch).is_some(), "UI font missing glyph {ch:?}");
    }

    let sdf = MirxFontProvider::from_mirx(DISPLAY_SDF_32_MIRX, &PayloadLimits::EMBEDDED)
        .expect("display sdf font");
    for ch in parse_section(CHARSET_MANIFEST, "[sdf]") {
        assert!(sdf.map_char(ch).is_some(), "SDF font missing glyph {ch:?}");
    }

    #[cfg(feature = "cjk-font")]
    {
        let cjk = MirxFontProvider::from_mirx(CJK_COV4_16_MIRX, &PayloadLimits::EMBEDDED)
            .expect("cjk cov4 font");
        for ch in parse_section(CHARSET_MANIFEST, "[cjk]") {
            assert!(cjk.map_char(ch).is_some(), "CJK font missing glyph {ch:?}");
        }
    }
}

#[test]
fn bundled_textures_decode_zero_copy_and_support_i4_repalette() {
    let tex = BenchTextures::load();
    assert_eq!(
        (tex.radar_rgb565.width(), tex.radar_rgb565.height()),
        (64, 64)
    );
    assert_eq!(tex.radar_rgb565.format(), ColorFormat::RGB565Swapped);

    assert_eq!(
        (tex.orb_rgba8888.width(), tex.orb_rgba8888.height()),
        (48, 48)
    );
    assert_eq!(tex.orb_rgba8888.format(), ColorFormat::RGBA8888);

    assert_eq!(
        (tex.bezel_9slice.width(), tex.bezel_9slice.height()),
        (24, 24)
    );
    assert_eq!(tex.bezel_9slice.format(), ColorFormat::RGBA8888);

    assert_eq!((tex.emblem_i4.width(), tex.emblem_i4.height()), (32, 32));
    assert!(tex.emblem_i4.indexed_format().is_some());

    // Verify v0.64.0 Texture::repaletted works cleanly on the bundled I4 emblem.
    const ALT_RGBA: [u8; 64] = [
        0, 0, 0, 0, 20, 28, 32, 255, 30, 44, 52, 255, 46, 68, 78, 255, 64, 102, 114, 255, 78, 148,
        152, 255, 78, 184, 176, 255, 78, 205, 196, 255, 112, 224, 214, 255, 160, 238, 230, 255,
        244, 179, 80, 255, 255, 204, 112, 255, 165, 138, 245, 255, 255, 106, 90, 255, 214, 226,
        228, 255, 245, 250, 250, 255,
    ];
    let palette = IndexedPalette::from_rgba_bytes(&ALT_RGBA).expect("valid 16-entry palette");
    let repaletted = tex
        .emblem_i4
        .repaletted(palette)
        .expect("I4 emblem must repalette cleanly");
    assert_eq!((repaletted.width(), repaletted.height()), (32, 32));
}
