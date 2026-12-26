//! Embedded compact MIRX benchmark fonts and textures (`~96.5 KiB` default Flash,
//! `~131 KiB` with `cjk-font`, zero static RAM bloat).

use mirui::app::plugin::{Plugin, PluginContext};
use mirui::core::cache::Handle;
use mirui::render::font::{Font, FontManager, FontStack, FontToken};
use mirui::render::texture::Texture;
use mirx::reader::PayloadLimits;

/// Single-source charset manifest used to generate and test the bundled MIRX fonts.
pub const CHARSET_MANIFEST: &str = include_str!("../assets/charset.txt");

/// 16px 4-bit coverage UI font (full ASCII + telemetry punctuation `·°×µ→•—`).
pub const UI_COV4_16_MIRX: &[u8] = include_bytes!("../assets/ui_cov4_16.mirx");
/// Multi-strike (`8..=16px`) 4-bit coverage UI font enabling 1:1 zero-resample crisp rendering.
pub const UI_MULTI_A4_MIRX: &[u8] = include_bytes!("../assets/ui_multi_a4.mirx");
/// Multi-strike (`8..=16px`) 1-bit pixel bitmap UI font enabling zero-readback sharp rendering.
pub const UI_MULTI_A1_MIRX: &[u8] = include_bytes!("../assets/ui_multi_a1.mirx");
/// 32px 8-bit signed-distance display font (`0-9A-Zmspx.:%+-/°`) for crisp scaled numerals.
pub const DISPLAY_SDF_32_MIRX: &[u8] = include_bytes!("../assets/display_sdf_32.mirx");
/// 16px 4-bit coverage CJK subset font (enabled with `feature = "cjk-font"`).
#[cfg(feature = "cjk-font")]
pub const CJK_COV4_16_MIRX: &[u8] = include_bytes!("../assets/cjk_cov4_16.mirx");

#[repr(C, align(16))]
struct AlignedBytes<const N: usize>([u8; N]);

macro_rules! include_aligned_bytes {
    ($path:literal) => {{
        const ALIGNED: &AlignedBytes<{ include_bytes!($path).len() }> =
            &AlignedBytes(*include_bytes!($path));
        &ALIGNED.0
    }};
}

/// 64×64 opaque `RGB565Swapped` telemetry radar tile (exercises `blit_fast` 1:1 path).
pub const TILE_RADAR_RGB565_MIRX: &[u8] =
    include_aligned_bytes!("../assets/tile_radar_rgb565.mirx");
/// 48×48 anti-aliased `RGBA8888` orbital badge (exercises alpha-blended blit & 2D rotation).
pub const BADGE_ORB_RGBA8888_MIRX: &[u8] =
    include_aligned_bytes!("../assets/badge_orb_rgba8888.mirx");
/// 24×24 chamfered `RGBA8888` instrument panel bezel (exercises `NineSlice` stretching).
pub const BEZEL_9SLICE_RGBA8888_MIRX: &[u8] =
    include_aligned_bytes!("../assets/bezel_9slice_rgba8888.mirx");
/// 32×32 `I4` 16-color indexed chevron emblem (exercises `Texture::repaletted`).
pub const EMBLEM_I4_MIRX: &[u8] = include_aligned_bytes!("../assets/emblem_i4.mirx");

/// Custom font token for the 32px SDF display typeface (digits & telemetry headers).
pub const FONT_DISPLAY_SDF: FontToken = FontToken::custom("bench_display_sdf");
/// Custom font token for the optional 16px CJK coverage fallback typeface.
pub const FONT_CJK: FontToken = FontToken::custom("bench_cjk");

/// UI font strike mode used by [`BenchFontPlugin`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BenchFontMode {
    /// Single 16px `A4` strike (golden standard reference; exercises scaled glyph resampling).
    #[default]
    ScaledA4,
    /// Multi-strike (`8..=16px`) 4-bit `A4` coverage strikes (exact 1:1 pixel-crisp AA glyphs).
    MultiStrikeA4,
    /// Multi-strike (`8..=16px`) 1-bit `A1` pixel bitmap strikes (zero-readback sharp glyphs).
    MultiStrikeA1,
}

/// Registers the compact benchmark MIRX fonts into `FontManager`.
///
/// **Inserts**
/// - resource: `FontToken::Default`, `FontToken::Heading`, `FontToken::Mono`, `FONT_DISPLAY_SDF`, and (under `cjk-font`) `FONT_CJK` / `FontToken::FALLBACK` in `FontManager`
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `build`
#[derive(Clone, Copy, Debug, Default)]
pub struct BenchFontPlugin {
    pub mode: BenchFontMode,
}

impl BenchFontPlugin {
    pub const fn with_mode(mode: BenchFontMode) -> Self {
        Self { mode }
    }
}

impl Plugin for BenchFontPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        let ui_bytes: &'static [u8] = match self.mode {
            BenchFontMode::ScaledA4 => UI_COV4_16_MIRX,
            BenchFontMode::MultiStrikeA4 => UI_MULTI_A4_MIRX,
            BenchFontMode::MultiStrikeA1 => UI_MULTI_A1_MIRX,
        };
        let ui = Font::from_mirx_with("Bench UI", 16, ui_bytes, &PayloadLimits::EMBEDDED)
            .expect("bundled Bench UI font must decode");
        let sdf = Font::from_mirx_with(
            "Bench Display SDF",
            32,
            DISPLAY_SDF_32_MIRX,
            &PayloadLimits::EMBEDDED,
        )
        .expect("bundled Bench Display SDF font must decode");
        let Some(manager) = app.world.resource::<FontManager>() else {
            return;
        };
        manager.add_static(FontToken::Default, ui.clone());
        manager.add_static(FontToken::Heading, ui.clone());
        manager.add_static(FontToken::Mono, ui);
        manager.add_static(FONT_DISPLAY_SDF, sdf);

        #[cfg(feature = "cjk-font")]
        {
            let cjk =
                Font::from_mirx_with("Bench CJK", 16, CJK_COV4_16_MIRX, &PayloadLimits::EMBEDDED)
                    .expect("bundled Bench CJK font must decode");
            manager.add_static(FONT_CJK, cjk.clone());
            manager.add_static(FontToken::FALLBACK, cjk);
        }
    }
}

/// Primary UI font stack (automatically falls back to `FONT_CJK` when `cjk-font` is enabled).
pub fn ui_font_stack() -> FontStack {
    #[cfg(feature = "cjk-font")]
    {
        static FALLBACKS: [FontToken; 1] = [FONT_CJK];
        FontStack::new(FontToken::Default).with_fallbacks(&FALLBACKS[..])
    }
    #[cfg(not(feature = "cjk-font"))]
    {
        FontStack::new(FontToken::Default)
    }
}

/// Zero-copy static handles to the four bundled MIRX benchmark textures.
#[derive(Clone)]
pub struct BenchTextures {
    pub radar_rgb565: Handle<Texture<'static>>,
    pub orb_rgba8888: Handle<Texture<'static>>,
    pub bezel_9slice: Handle<Texture<'static>>,
    pub emblem_i4: Handle<Texture<'static>>,
}

impl BenchTextures {
    /// Open all bundled RAW MIRX textures without copying pixel payloads.
    pub fn load() -> Self {
        Self {
            radar_rgb565: Handle::new(
                Texture::from_mirx(TILE_RADAR_RGB565_MIRX).expect("radar rgb565 texture"),
            ),
            orb_rgba8888: Handle::new(
                Texture::from_mirx(BADGE_ORB_RGBA8888_MIRX).expect("orb rgba8888 texture"),
            ),
            bezel_9slice: Handle::new(
                Texture::from_mirx(BEZEL_9SLICE_RGBA8888_MIRX).expect("bezel 9slice texture"),
            ),
            emblem_i4: Handle::new(Texture::from_mirx(EMBLEM_I4_MIRX).expect("emblem i4 texture")),
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/assets.rs"]
mod tests;
