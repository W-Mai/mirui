use crate::app::plugin::{Plugin, PluginContext};
use crate::render::font::{Font, FontManager, FontToken};

/// MiSans Normal, the gallery's CJK face. Shared with demos that need full
/// ASCII punctuation, such as Iris readouts.
pub(in crate::gallery) const FONT_BYTES: &[u8] = include_bytes!("../demos/assets/play_ui.mirx");
/// Geist Regular (OFL, see `assets/licenses/UI-Geist-OFL.txt`), Latin only:
/// the samples' face for words and figures, with MiSans behind it.
pub(in crate::gallery) const GEIST_BYTES: &[u8] = include_bytes!("../demos/assets/ui_geist.mirx");
// The compact build never links the enlarged artwork.
#[cfg(any(not(feature = "std"), test))]
pub(in crate::gallery) const PIXEL_FONT_BYTES: &[u8] =
    include_bytes!("../demos/assets/play_pixel.mirx");
#[cfg(not(feature = "std"))]
const GAME_LABELS: &[u8] = PIXEL_FONT_BYTES;
#[cfg(not(feature = "std"))]
const GAME_TITLES: &[u8] = include_bytes!("../demos/assets/play/titles.mirx");
// Same metrics and one-to-one strikes. The renderer selects the extra
// outlines baked at physical sizes for scaled windows and browser canvases.
#[cfg(feature = "std")]
const GAME_LABELS: &[u8] = include_bytes!("../demos/assets/play/labels-hd.mirx");
#[cfg(feature = "std")]
const GAME_TITLES: &[u8] = include_bytes!("../demos/assets/play/titles-hd.mirx");
const GRID: u16 = 10;
#[cfg(test)]
const FONT_CHARSET: &str = include_str!("../demos/assets/play_charset.txt");

/// Registers the gallery UI typeface for every semantic font role used by
/// the gallery samples: Geist for Latin text and figures, backed by MiSans
/// for Chinese and every other glyph Geist lacks.
///
/// **Inserts**
/// - resource: `FontManager` static entries for `Default`, `Heading`, `Mono`
///   and `FontToken::FALLBACK`
#[derive(Default)]
pub(in crate::gallery) struct PlayFontPlugin;

impl Plugin for PlayFontPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        let limits = &mirx::reader::PayloadLimits::HOST;
        let geist = Font::from_mirx_with("MIRUI Play", 12, GEIST_BYTES, limits)
            .expect("MIRUI Play font must decode");
        let misans = Font::from_mirx_with("MIRUI Play CJK", 12, FONT_BYTES, limits)
            .expect("MIRUI Play CJK font must decode");
        register_every_role(app, geist);
        if let Some(manager) = app.world.resource::<FontManager>() {
            manager.add_static(FontToken::FALLBACK, misans);
        }
    }
}

// Noto Sans SC, for headings, numeric counters and larger legends.
pub(crate) const TITLE_FACE: FontToken = FontToken::custom("play-title");

/// Registers the illustrated games' UI faces.
///
/// **Inserts**
/// - resource: `FontManager` static entries for `Default`, `Heading`, and `Mono`
#[derive(Default)]
pub(in crate::gallery) struct GameFontPlugin;

impl Plugin for GameFontPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        let font = Font::from_mirx_with(
            "Play Label",
            GRID,
            GAME_LABELS,
            &mirx::reader::PayloadLimits::HOST,
        )
        .expect("Play labels must decode");
        #[cfg(not(feature = "std"))]
        let font = font.with_pixel_grid(GRID);
        register_every_role(app, font);
        if let Some(fonts) = app.world.resource::<FontManager>() {
            let title = Font::from_mirx_with(
                "Play Title",
                14,
                GAME_TITLES,
                &mirx::reader::PayloadLimits::HOST,
            )
            .expect("Play titles must decode");
            fonts.add_static(TITLE_FACE, title);
        }
    }
}

fn register_every_role(app: &mut PluginContext<'_>, font: Font) {
    let Some(manager) = app.world.resource::<FontManager>() else {
        return;
    };
    manager.add_static(FontToken::Default, font.clone());
    manager.add_static(FontToken::Heading, font.clone());
    manager.add_static(FontToken::Mono, font);
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/play/font.rs"]
mod tests;
