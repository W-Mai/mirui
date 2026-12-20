use super::{ARABIC_FONT, CJK_FONT, DEVANAGARI_FONT, ELLIPSIS_FONT, THAI_FONT, UI_FONT};
use crate::prelude::*;
use crate::render::font::FontStack;
use crate::render::font::{Font, FontManager};
use crate::ui::widgets::text::FontFeature;

pub(super) const UI: FontToken = FontToken::custom("typography_ui");
pub(super) const CJK: FontToken = FontToken::custom("typography_cjk");
pub(super) const ARABIC: FontToken = FontToken::custom("typography_arabic");
pub(super) const DEVANAGARI: FontToken = FontToken::custom("typography_devanagari");
pub(super) const THAI: FontToken = FontToken::custom("typography_thai");
pub(super) const ELLIPSIS: FontToken = FontToken::custom("typography_ellipsis");
pub(super) static FALLBACKS: [FontToken; 5] = [CJK, ARABIC, DEVANAGARI, THAI, ELLIPSIS];
pub(super) const FEATURES_OFF: [FontFeature; 2] =
    [FontFeature::new(*b"liga", 0), FontFeature::new(*b"kern", 0)];
pub(super) const LIVE_SAMPLE: &str = "office AVATAR · 中文字体排版 · مرحبا · किरण · ภาษาไทย";

static WAVE_BASELINE: Path = path!(M 4 68 C 38 16 92 14 126 50 C 148 74 170 68 188 34);

fn font(bytes: &'static [u8], family: &'static str) -> Font {
    Font::from_mirx_with(family, 24, bytes, &mirx::reader::PayloadLimits::HOST)
        .expect("Typography Lab font")
}

#[compose]
pub(crate) fn register_fonts() {
    res!(FontManager).with(|manager| {
        manager.add_static(UI, font(UI_FONT, "MiSans UI"));
        manager.add_static(CJK, font(CJK_FONT, "MiSans CJK"));
        manager.add_static(ARABIC, font(ARABIC_FONT, "MiSans Arabic"));
        manager.add_static(DEVANAGARI, font(DEVANAGARI_FONT, "Noto Sans Devanagari"));
        manager.add_static(THAI, font(THAI_FONT, "Noto Sans Thai"));
        manager.add_static(ELLIPSIS, font(ELLIPSIS_FONT, "Noto Sans"));
    });
}

pub(super) fn register_path(mut paths: crate::text::PathAccess<'_>) -> PathId {
    paths
        .insert_static(WAVE_BASELINE.commands())
        .expect("static typography path")
}

pub(super) fn mixed_stack() -> FontStack {
    FontStack::new(UI).with_fallbacks(&FALLBACKS[..])
}
