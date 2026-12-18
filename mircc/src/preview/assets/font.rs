//! Interactive `FONT` `.mirx` specimen viewer with live editable sample text
//! (`TextInput` + `#[mirui::model]`), smart CJK/Latin default pangram detection,
//! and a scrollable `Scroll` glyph map covering up to 512 glyphs.

use std::borrow::Cow;
use std::rc::Rc;

use mirui::core::resource::SharedBytes;
use mirui::ecs::Entity;
use mirui::input::event::focus::FocusState;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager, FontStack, FontToken};
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirui::ui::widgets::{TextDocument, TextEditing};
use mirx::reader::PayloadLimits;

use super::{
    AssetBuildParams, GuestApp, GuestFlushDamage, compose_embedded_header, format_bytes,
    new_guest_app,
};
use crate::preview::hud::style::{
    BORDER, CANVAS, ELEVATED, INK, MUTED, PANEL, PRIMARY, PRIMARY_BORDER, label,
};

#[mirui::model]
struct FontSpecimenModel {
    #[observe]
    pub sample: String,
    pub doc: mirui::model!(owned TextDocument),
}

#[mirui::model]
impl FontSpecimenModel {
    fn sync_from_doc(&mut self) {
        let next = self.doc.read(|s| s.to_string());
        if self.sample != next {
            self.sample = next;
        }
    }
}

fn collect_font_sample_chars(face: mirx::font::FontView<'_>, limit: usize) -> Vec<char> {
    let cmap = face.cmap();
    let mut chars = Vec::with_capacity(cmap.len().min(limit));
    for idx in 0..cmap.len() {
        if chars.len() >= limit {
            break;
        }
        if let Some(entry) = cmap.get(idx) {
            let ch = entry.scalar();
            if !ch.is_control() && !ch.is_whitespace() {
                chars.push(ch);
            }
        }
    }
    chars
}

fn pick_default_specimen(face: mirx::font::FontView<'_>, sample_chars: &[char]) -> String {
    let cmap = face.cmap();
    let has_cjk = cmap.lookup('汉').is_some()
        || cmap.lookup('字').is_some()
        || cmap.lookup('的').is_some()
        || sample_chars
            .iter()
            .any(|&c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    let has_latin = sample_chars.iter().any(|c| c.is_ascii_alphabetic());

    if has_cjk {
        const CURATED_CJK: &[&str] = &[
            "你好世界 · 字体预览",
            "中文测试 · 界面预览",
            "快速预览 · 文字排版",
        ];
        let cjk_sample: String = CURATED_CJK
            .iter()
            .copied()
            .find(|phrase| {
                phrase
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .all(|ch| cmap.lookup(ch).is_some())
            })
            .map(str::to_owned)
            .unwrap_or_else(|| {
                sample_chars
                    .iter()
                    .copied()
                    .filter(|&c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
                    .take(10)
                    .collect()
            });
        if !cjk_sample.is_empty() {
            return if has_latin {
                format!("AaBb 0123 · {cjk_sample}")
            } else {
                cjk_sample
            };
        }
    }
    if has_latin {
        "AaBbCc 0123456789 — The quick brown fox".to_string()
    } else {
        sample_chars.iter().take(24).collect()
    }
}

#[mirui::event]
fn font_specimen_escape(ev: event!(Key), focus: res!(mut FocusState)) -> bool {
    if ev.pressed && ev.physical == Some(PhysicalKey::Escape) {
        focus.focused = None;
        return true;
    }
    false
}

#[mirui::compose]
fn font_viewer_ui(
    embedded_chrome: bool,
    primary_meta: String,
    size_chip: String,
    specimen: model!(FontSpecimenModel),
    grid_count_chip: String,
    grid_lines: Vec<String>,
    preview_token: FontToken,
) -> Entity {
    const FALLBACK_DEFAULT_FONT: &[FontToken] = &[FontToken::Default];
    let input_stack = FontStack::new(preview_token.clone()).with_fallbacks(FALLBACK_DEFAULT_FONT);
    let t1 = preview_token.clone();
    let t2 = preview_token.clone();
    let t3 = preview_token.clone();
    let doc = specimen.doc();
    let spec_on_change = specimen.clone();
    let body_pad = if embedded_chrome {
        Padding::all(12)
    } else {
        Padding {
            top: Dimension::px(42),
            right: Dimension::px(12),
            bottom: Dimension::px(12),
            left: Dimension::px(12),
        }
    };
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: CANVAS,
            align: AlignItems::Stretch
        ) {
            if embedded_chrome {
                compose_embedded_header ("FONT".to_string(), primary_meta, vec![size_chip])
            }
            Column (
                width: Dimension::FULL,
                grow: Fixed::ONE,
                padding: body_pad,
                gap: 10,
                align: AlignItems::Stretch
            ) {
                Column (
                    width: Dimension::FULL,
                    padding: Padding::hv_px(12, 10),
                    gap: 8,
                    border_radius: 8,
                    border_width: 1,
                    border_color: BORDER,
                    bg_color: PANEL,
                    align: AlignItems::Stretch,
                    shrink: Fixed::ZERO
                ) {
                    Row (
                        width: Dimension::FULL,
                        gap: 8,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween
                    ) {
                        Text ("SPECIMEN", text_color: MUTED, font_size: 9, paragraph: label())
                        TextInput (
                            id: "font_specimen_input",
                            width: 300,
                            height: 22,
                            padding: Padding::hv_px(7, 3),
                            font_size: 11,
                            font_stack: input_stack,
                            text_color: INK,
                            cursor_color: PRIMARY,
                            focus_border_color: PRIMARY,
                            placeholder_color: MUTED,
                            bg_color: CANVAS,
                            border: (PRIMARY_BORDER, 1),
                            border_radius: 5
                        ) [
                            TextEditing::new(doc),
                        ]
                            on Key(font_specimen_escape::callback())
                            on TextEditing::Changed { spec_on_change.sync_from_doc(); }
                    }
                    Row (gap: 10, align: AlignItems::Center) {
                        Row (
                            width: 34,
                            padding: Padding::hv_px(4, 2),
                            border_radius: 4,
                            bg_color: ELEVATED,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Text ("26px", text_color: MUTED, font_size: 9, paragraph: label())
                        }
                        Text (
                            ${ specimen.sample().clone() },
                            text_color: INK,
                            font_size: 26,
                            font: t1
                        )
                    }
                    Row (gap: 10, align: AlignItems::Center) {
                        Row (
                            width: 34,
                            padding: Padding::hv_px(4, 2),
                            border_radius: 4,
                            bg_color: ELEVATED,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Text ("18px", text_color: MUTED, font_size: 9, paragraph: label())
                        }
                        Text (
                            ${ specimen.sample().clone() },
                            text_color: INK,
                            font_size: 18,
                            font: t2
                        )
                    }
                    Row (gap: 10, align: AlignItems::Center) {
                        Row (
                            width: 34,
                            padding: Padding::hv_px(4, 2),
                            border_radius: 4,
                            bg_color: ELEVATED,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Text ("12px", text_color: MUTED, font_size: 9, paragraph: label())
                        }
                        Text (
                            ${ specimen.sample().clone() },
                            text_color: INK,
                            font_size: 12,
                            font: t3
                        )
                    }
                }
                Column (
                    width: Dimension::FULL,
                    grow: Fixed::ONE,
                    padding: Padding::hv_px(12, 10),
                    gap: 6,
                    border_radius: 8,
                    border_width: 1,
                    border_color: BORDER,
                    bg_color: PANEL,
                    align: AlignItems::Stretch
                ) {
                    Row (
                        width: Dimension::FULL,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween,
                        shrink: Fixed::ZERO
                    ) {
                        Text ("GLYPH MAP", text_color: MUTED, font_size: 9, paragraph: label())
                        Text (
                            grid_count_chip,
                            text_color: MUTED,
                            font_size: 9,
                            paragraph: label()
                        )
                    }
                    Scroll (
                        width: Dimension::FULL,
                        grow: Fixed::ONE,
                        clip_children: true,
                        gap: 4
                    ) {
                        walk grid_lines with line {
                            Text (
                                line,
                                text_color: INK,
                                font_size: 14,
                                font: preview_token.clone()
                            )
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn build_font_viewer_app(
    payload: &[u8],
    params: &AssetBuildParams<'_>,
    ui_fonts: FontManager,
    flushed: GuestFlushDamage,
) -> Result<(GuestApp, String), String> {
    let shared: SharedBytes = Rc::<[u8]>::from(payload).into();
    let face = mirx::font::FontView::open(&shared, &PayloadLimits::HOST)
        .map_err(|err| format!("failed to open FONT payload: {err:?}"))?;
    let glyph_count = face.cmap().len();
    let chars_per_row = (usize::from(params.width).saturating_sub(64) / 20).clamp(14, 34);
    let sample_limit = glyph_count.min(512);
    let sample_chars = collect_font_sample_chars(face, sample_limit);
    let default_sample = pick_default_specimen(face, &sample_chars);

    let preview_font =
        Font::from_mirx_payload_owned("PreviewFont", 16, shared, &PayloadLimits::HOST)
            .map_err(|err| format!("failed to decode FONT payload: {err:?}"))?;
    let preview_token = FontToken::Custom(Cow::Borrowed("preview_font"));
    ui_fonts.add_static(preview_token.clone(), preview_font);

    {
        let mut st = params.control.borrow_mut();
        st.asset_size = None;
        st.active_texture = None;
        st.frame_status = None;
    }

    let size_chip = format_bytes(payload.len());
    let primary_meta = format!("{glyph_count} glyphs");
    let meta = format!("FONT · {primary_meta} · {size_chip}");
    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        ui_fonts,
        flushed,
    );

    let grid_count_chip = if sample_chars.len() >= glyph_count {
        format!("All {glyph_count} glyphs")
    } else {
        format!(
            "First {} of {glyph_count} glyphs (scroll)",
            sample_chars.len()
        )
    };
    let grid_lines: Vec<String> = sample_chars
        .chunks(chars_per_row)
        .map(|chunk| chunk.iter().map(|c| format!("{c} ")).collect())
        .collect();

    let mut doc = TextDocument::new();
    let _ = doc.set_capacity(256);
    let _ = doc.set_text(&default_sample);
    let specimen = app
        .add_model(FontSpecimenModel {
            sample: default_sample,
            doc: doc.into(),
        })
        .finish();

    let root = app.spawn_root().id();
    app.compose(
        root,
        font_viewer_ui(
            params.embedded_chrome,
            primary_meta,
            size_chip,
            specimen,
            grid_count_chip,
            grid_lines,
            preview_token,
        ),
    );
    app.step();
    Ok((app, meta))
}
