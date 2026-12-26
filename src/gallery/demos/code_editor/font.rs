//! Embedded native MIRX 1-bit monospace pixel font (`prompter-pixel.mirx`, Fusion Pixel 12px
//! Monospaced, `6px` ASCII cell pitch, full printable ASCII `0x20..=0x7E`).

use crate::app::plugin::{Plugin, PluginContext};
use crate::render::font::{Font, FontManager, FontToken};

const MONO_MIRX_BYTES: &[u8] = include_bytes!("../assets/prompter-pixel.mirx");
pub(super) const MONO_PIXEL_GRID: u16 = 12;

/// Decode the embedded `12px` 1-bit monospace MIRX font (`6px` ASCII pitch, `12px` pixel grid).
#[must_use]
pub fn mono_pixel_font() -> Font {
    Font::from_mirx_with(
        "Fusion Pixel 12 Mono",
        MONO_PIXEL_GRID,
        MONO_MIRX_BYTES,
        &mirx::reader::PayloadLimits::HOST,
    )
    .expect("bundled prompter-pixel.mirx must decode")
    .with_pixel_grid(MONO_PIXEL_GRID)
}

/// Registers the bundled MIRX monospace pixel font in the active [`FontManager`].
///
/// **Inserts**
/// - resource: static `FontToken::Mono` entry (and `Default` / `Heading` when `all_roles` is set)
pub(super) struct CodeEditorFontPlugin {
    all_roles: bool,
}

impl CodeEditorFontPlugin {
    pub(super) const fn desktop_mono() -> Self {
        Self { all_roles: false }
    }

    pub(super) const fn compact_all_roles() -> Self {
        Self { all_roles: true }
    }
}

impl Plugin for CodeEditorFontPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        let Some(manager) = app.world.resource::<FontManager>() else {
            return;
        };
        let font = mono_pixel_font();
        if self.all_roles {
            manager.add_static(FontToken::Default, font.clone());
            manager.add_static(FontToken::Heading, font.clone());
        }
        manager.add_static(FontToken::Mono, font);
    }
}
