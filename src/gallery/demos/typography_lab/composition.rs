use alloc::borrow::Cow;

use super::caret::CaretOverlay;
use super::caret::caret_overlay_view;
use super::contour::RasterContour;
use super::contour::raster_contour_view;
use super::runtime::{ARABIC, CJK, DEVANAGARI, FEATURES_OFF, LIVE_SAMPLE, THAI, UI, mixed_stack};
use super::runtime::{register_fonts, register_path};
use super::state::{TypographyModel, align_label, live_paragraph, overflow_label, wrap_label};
use super::style::{
    ACCENT, ACTIVE_RENDER_PATH, BACKGROUND, BORDER, HIT, MUTED, PANEL, PANEL_ALT, RAISED, TEXT,
    VIOLET,
};
use crate::gallery::brand::MiruiMark;
use crate::prelude::*;
use crate::render::text_style::UnderlineStyle;
use crate::types::Transform3D;
use crate::ui::theme::ThemedColor;
use crate::ui::widgets::text::{TextSpan, TextStyle, TextUnderline};
use crate::ui::widgets::{
    FontFeatures, LanguageTag, ParagraphStyle, ShapingPolicy, TextDirection, TextOverflow,
    TextWrap, WidgetTransform3D,
};

pub(super) const EMPHASIS_TEXT: &str = "Bold Italic Dim Strike Tag";
pub(super) const UNDERLINE_TEXT: &str = "Single  Double  Curly\nDotted  Dashed";

const fn styled_span(
    start: usize,
    end: usize,
    color: Option<ColorToken>,
    bg: Option<ColorToken>,
    style: TextStyle,
) -> TextSpan {
    let mut span = TextSpan::new(start..end).text_style(style);
    span.color = match color {
        Some(c) => Some(ThemedColor::Token(c)),
        None => None,
    };
    span.bg = match bg {
        Some(c) => Some(ThemedColor::Token(c)),
        None => None,
    };
    span
}

const fn underlined_span(
    start: usize,
    end: usize,
    style: UnderlineStyle,
    token: ColorToken,
) -> TextSpan {
    styled_span(
        start,
        end,
        Some(token),
        None,
        TextStyle::PLAIN.with_underline(TextUnderline {
            style,
            color: Some(ThemedColor::Token(token)),
        }),
    )
}

pub(super) static EMPHASIS_SPANS: [TextSpan; 5] = [
    styled_span(0, 4, Some(TEXT), None, TextStyle::BOLD),
    styled_span(5, 11, Some(ACCENT), None, TextStyle::ITALIC),
    styled_span(12, 15, Some(TEXT), None, TextStyle::DIM),
    styled_span(16, 22, Some(MUTED), None, TextStyle::STRIKETHROUGH),
    styled_span(
        23,
        26,
        Some(ColorToken::OnPrimary),
        Some(ColorToken::Primary),
        TextStyle::BOLD,
    ),
];

pub(super) static UNDERLINE_SPANS: [TextSpan; 5] = [
    underlined_span(0, 6, UnderlineStyle::Single, ColorToken::Success),
    underlined_span(8, 14, UnderlineStyle::Double, ColorToken::Primary),
    underlined_span(16, 21, UnderlineStyle::Curly, ColorToken::Error),
    underlined_span(22, 28, UnderlineStyle::Dotted, ColorToken::Tertiary),
    underlined_span(30, 36, UnderlineStyle::Dashed, ColorToken::Secondary),
];

fn paragraph(language: Option<&'static str>, direction: TextDirection) -> ParagraphStyle {
    ParagraphStyle {
        wrap: TextWrap::Word,
        direction,
        language: language.map(|tag| LanguageTag::parse(tag).expect("language tag")),
        shaping: ShapingPolicy::Required,
        ..ParagraphStyle::default()
    }
}

fn plain_paragraph() -> ParagraphStyle {
    ParagraphStyle {
        wrap: TextWrap::NoWrap,
        max_lines: Some(1),
        ..ParagraphStyle::default()
    }
}

fn bounded_paragraph(lines: u16) -> ParagraphStyle {
    ParagraphStyle {
        wrap: if lines == 1 {
            TextWrap::NoWrap
        } else {
            TextWrap::Word
        },
        overflow: TextOverflow::Ellipsis,
        max_lines: Some(lines),
        shaping: ShapingPolicy::Required,
        ..ParagraphStyle::default()
    }
}

fn features_off() -> ParagraphStyle {
    ParagraphStyle {
        wrap: TextWrap::NoWrap,
        max_lines: Some(1),
        features: FontFeatures::borrowed(&FEATURES_OFF).expect("bounded features"),
        ..ParagraphStyle::default()
    }
}

fn typography_grid_height(document_width: Fixed) -> Fixed {
    const PANEL_COUNT: i32 = 9;
    const PANEL_MIN_WIDTH: i32 = 220;
    const PANEL_HEIGHT: i32 = 186;
    const PATH_PANEL_EXTRA_HEIGHT: i32 = 26;
    const GAP: i32 = 12;
    const DOCUMENT_HORIZONTAL_PADDING: i32 = 36;

    let available = (document_width.to_int() - DOCUMENT_HORIZONTAL_PADDING).max(1);
    let columns = ((available + GAP) / (PANEL_MIN_WIDTH + GAP)).clamp(1, PANEL_COUNT);
    let rows = (PANEL_COUNT + columns - 1) / columns;
    Fixed::from_int(rows * PANEL_HEIGHT + PATH_PANEL_EXTRA_HEIGHT + (rows - 1) * GAP)
}

fn typography_controls_height(document_width: Fixed) -> Fixed {
    const DOCUMENT_HORIZONTAL_PADDING: i32 = 36;
    const CONTROL_HORIZONTAL_PADDING: i32 = 24;
    const COLUMN_MIN_WIDTH: i32 = 250;
    const COLUMN_GAP: i32 = 14;
    const LIVE_COLUMN_HEIGHT: i32 = 130;
    const SETTINGS_COLUMN_HEIGHT: i32 = 100;
    const ROW_GAP: i32 = 12;

    let inner_width =
        document_width.to_int() - DOCUMENT_HORIZONTAL_PADDING - CONTROL_HORIZONTAL_PADDING;
    let content_height = if inner_width >= COLUMN_MIN_WIDTH * 2 + COLUMN_GAP {
        LIVE_COLUMN_HEIGHT
    } else {
        LIVE_COLUMN_HEIGHT + ROW_GAP + SETTINGS_COLUMN_HEIGHT
    };
    Fixed::from_int(content_height + CONTROL_HORIZONTAL_PADDING)
}

#[compose]
fn build_widgets(model: model!(TypographyModel), wave_path: PathId) {
    //~focus-start
    ui! {
        Scroll (
            id: "typography_lab_shell",
            clip_children: true,
            bg_color: BACKGROUND
        ) {
            Column (
                id: "typography_lab_document",
                frame: (Dimension::FULL, Dimension::Content),
                min_height: Dimension::FULL,
                padding: 18,
                gap: 14
            ) {
                Row (
                    id: "typography_lab_header",
                    min_height: 70,
                    wrap: FlexWrap::Wrap,
                    align: AlignItems::Center,
                    row_gap: 4,
                    column_gap: 14
                ) {
                    View (frame: 32) [
                        MiruiMark,
                    ]
                    Column (grow: 1, min_width: 150, gap: 3, align: AlignItems::Stretch) {
                        Text (
                            "Typography Lab",
                            font: UI,
                            font_size: 22,
                            text_color: TEXT,
                            paragraph: bounded_paragraph(1)
                        )
                        Text (
                            "中文排版 · borrowed MIRX · bounded shaping",
                            min_height: 18,
                            font_stack: mixed_stack(),
                            font_size: 13,
                            text_color: MUTED,
                            paragraph: bounded_paragraph(2)
                        )
                    }
                    Text (
                        id: "typography_panel_count",
                        "9 test panels",
                        frame: (Dimension::percent(32), 28),
                        min_width: 96,
                        max_width: 132,
                        bg_color: PANEL,
                        border: (BORDER, 1),
                        border_radius: 14,
                        font: UI,
                        font_size: 12,
                        text_color: MUTED,
                        paragraph: ParagraphStyle::label()
                    )
                }
                Row (
                    id: "typography_lab_grid",
                    height: @id(typography_lab_document).width { typography_grid_height(typography_lab_document.width) },
                    wrap: FlexWrap::Wrap,
                    align: AlignItems::FlexStart,
                    row_gap: 12,
                    column_gap: 12
                ) {
                    Column (
                        id: "typography_latin",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 8,
                        clip_children: true,
                        bg_color: PANEL,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text ("Latin · GSUB/GPOS", font: UI, font_size: 12, text_color: MUTED)
                        Text (
                            id: "typography_latin_shaped",
                            "office ffi · AVATAR To",
                            font: UI,
                            font_size: 27,
                            text_color: TEXT,
                            paragraph: plain_paragraph()
                        )
                        Text (
                            id: "typography_latin_plain",
                            "office ffi · AVATAR To",
                            font: UI,
                            font_size: 17,
                            text_color: MUTED,
                            paragraph: features_off()
                        )
                        Text (
                            "top liga kern · bottom disabled",
                            font: UI,
                            font_size: 12,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_cjk",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 9,
                        clip_children: true,
                        bg_color: PANEL_ALT,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text ("CJK · glyph metrics", font: UI, font_size: 12, text_color: MUTED)
                        Text (
                            id: "typography_cjk_sample",
                            "中文字体排版",
                            font: CJK,
                            font_size: 30,
                            text_color: TEXT,
                            paragraph: plain_paragraph()
                        )
                        Text (
                            "真实 bearing · advance · atlas bounds",
                            font: UI,
                            font_size: 13,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_arabic",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 9,
                        clip_children: true,
                        bg_color: PANEL,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text (
                            "Arabic · RTL joining",
                            font: UI,
                            font_size: 12,
                            text_color: MUTED
                        )
                        Text (
                            id: "typography_arabic_sample",
                            "مَرْحَبًا بِالْعَالَمِ",
                            font: ARABIC,
                            font_size: 30,
                            text_color: TEXT,
                            paragraph: paragraph(Some("ar"), TextDirection::RightToLeft)
                        )
                        Text (
                            "joining · cursive · mark anchors",
                            font: UI,
                            font_size: 13,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_thai",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 9,
                        clip_children: true,
                        bg_color: PANEL_ALT,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text (
                            "Thai · mark placement",
                            font: UI,
                            font_size: 12,
                            text_color: MUTED
                        )
                        Text (
                            id: "typography_thai_sample",
                            "สวัสดีครับ · ตั้ง",
                            font: THAI,
                            font_size: 27,
                            text_color: TEXT,
                            paragraph: paragraph(Some("th"), TextDirection::LeftToRight)
                        )
                        Text (
                            "decomposition · GDEF mark filtering",
                            font: UI,
                            font_size: 13,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_devanagari",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 9,
                        clip_children: true,
                        bg_color: PANEL,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text (
                            "Devanagari · conjuncts",
                            font: UI,
                            font_size: 12,
                            text_color: MUTED
                        )
                        Text (
                            id: "typography_devanagari_sample",
                            "किरण · क्षत्रिय",
                            font: DEVANAGARI,
                            font_size: 27,
                            text_color: TEXT,
                            paragraph: paragraph(Some("hi"), TextDirection::LeftToRight)
                        )
                        Text (
                            "pre-base matra · conjunct forms",
                            font: UI,
                            font_size: 13,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_bidi",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 9,
                        clip_children: true,
                        bg_color: PANEL,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text (
                            "Mixed bidi · fallback",
                            font: UI,
                            font_size: 12,
                            text_color: MUTED
                        )
                        Text (
                            id: "typography_bidi_sample",
                            "mirui 42 · 中文字体排版 · مرحبا",
                            font_stack: mixed_stack(),
                            font_size: 21,
                            text_color: TEXT,
                            paragraph: ParagraphStyle {
                                max_lines: Some(1),
                                overflow: TextOverflow::Ellipsis,
                                ..paragraph(None, TextDirection::Auto)
                            }
                        )
                        Text (
                            "grapheme-safe face selection",
                            font: UI,
                            font_size: 13,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_rasters",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 7,
                        clip_children: true,
                        bg_color: PANEL_ALT,
                        border: (BORDER, 1),
                        border_radius: 10
                    ) {
                        Text ("Coverage · SDF", font: UI, font_size: 12, text_color: MUTED)
                        RasterContour (
                            id: "typography_contour",
                            font: UI,
                            character: 'S',
                            ppem: 56u16,
                            height: 88
                        )
                        Text (
                            "midpoint contour · actual packed A8 samples",
                            width: Dimension::FULL,
                            font: UI,
                            font_size: 11,
                            text_color: MUTED
                        )
                        Text (
                            ACTIVE_RENDER_PATH,
                            width: Dimension::FULL,
                            font: UI,
                            font_size: 10,
                            text_color: MUTED,
                            paragraph: plain_paragraph()
                        )
                    }
                    Column (
                        id: "typography_path",
                        grow: 1,
                        min_width: 220,
                        height: 212,
                        padding: 14,
                        gap: 6,
                        clip_children: true,
                        bg_color: PANEL,
                        border: (BORDER, 1),
                        border_radius: 10
                    ) {
                        Text ("Path and projective", font: UI, font_size: 12, text_color: MUTED)
                        View (height: 78) {
                            Text (
                                id: "typography_path_sample",
                                "mirui 42 · مرحبا",
                                path: wave_path,
                                left: 0,
                                top: 0,
                                frame: (190, 78),
                                font_stack: mixed_stack(),
                                font_size: 17,
                                text_color: TEXT,
                                paragraph: paragraph(None, TextDirection::Auto)
                            ) [
                                CaretOverlay {
                                    model: model.clone(),
                                    follows_probe: true,
                                },
                            ]
                                on Tap { model.set_path_probe(Point { x: event.x, y: event.y }); }
                                on DragMove { model.set_path_probe(Point { x: event.x, y: event.y }); }
                        }
                        View (id: "typography_projective_frame", height: 48, clip_children: true) [
                            WidgetTransform3D(
                                Transform3D::rotate_y_perspective(Fixed::from_int(-12), Fixed::from_int(500)),
                            ),
                        ] {
                            Text (
                                id: "typography_projective_sample",
                                "2.5D",
                                frame: (190, 48),
                                font: UI,
                                font_size: 20,
                                text_color: TEXT,
                                paragraph: ParagraphStyle::label()
                            )
                        }
                        Text (
                            text: format_args!(
                                "Pose {} B RAM / {} B wire · matrix {} B\nNative or caller-budgeted fallback",
                                core::mem::size_of::< textflow::placement::GlyphFrame > (),
                                mirx::scene::GlyphPose::WIRE_SIZE, mirx::types::Transform3D::WIRE_SIZE,
                            ),
                            capacity: 96,
                            frame: (Dimension::FULL, 24),
                            font: UI,
                            font_size: 9,
                            text_color: MUTED
                        )
                    }
                    Column (
                        id: "typography_spans",
                        grow: 1,
                        min_width: 220,
                        height: 186,
                        padding: 14,
                        gap: 6,
                        clip_children: true,
                        bg_color: PANEL_ALT,
                        border: (BORDER, 1),
                        border_radius: 10,
                        align: AlignItems::Stretch
                    ) {
                        Text (
                            "Spans · underlines · em",
                            font: UI,
                            font_size: 12,
                            text_color: MUTED
                        )
                        Text (
                            id: "typography_spans_emphasis",
                            EMPHASIS_TEXT,
                            spans: Cow::Borrowed(&EMPHASIS_SPANS[..]),
                            font: UI,
                            font_size: 13,
                            text_color: TEXT,
                            paragraph: bounded_paragraph(1)
                        )
                        Text (
                            id: "typography_spans_underlines",
                            UNDERLINE_TEXT,
                            spans: Cow::Borrowed(&UNDERLINE_SPANS[..]),
                            font: UI,
                            font_size: 14,
                            text_color: TEXT,
                            paragraph: bounded_paragraph(2)
                        )
                        Row (
                            id: "typography_em_strip",
                            font: UI,
                            font_size: ${ model.ppem() },
                            height: 40,
                            gap: Dimension::em_f32(0.25),
                            align: AlignItems::Center,
                            clip_children: true
                        ) {
                            View (
                                id: "typography_em_pill",
                                width: Dimension::em_f32(1.5),
                                height: Dimension::em_f32(0.5),
                                border_radius: 6,
                                bg_color: ACCENT
                            )
                            View (
                                id: "typography_em_unit",
                                width: Dimension::em_f32(0.5),
                                height: Dimension::em_f32(0.5),
                                border_radius: 4,
                                bg_color: VIOLET
                            )
                            View (
                                id: "typography_em_bar",
                                width: 1.em(),
                                height: Dimension::em_f32(0.25),
                                border_radius: 3,
                                bg_color: HIT
                            )
                        }
                        Text (
                            "5 underlines · 1.5em / 1em @ PPEM",
                            font: UI,
                            font_size: 11,
                            text_color: MUTED,
                            paragraph: bounded_paragraph(1)
                        )
                    }
                }
                Row (
                    id: "typography_controls",
                    height: @id(typography_lab_document).width { typography_controls_height(typography_lab_document.width) },
                    min_height: 154,
                    padding: 12,
                    wrap: FlexWrap::Wrap,
                    row_gap: 12,
                    column_gap: 14,
                    clip_children: true,
                    bg_color: PANEL,
                    border: (BORDER, 1),
                    border_radius: 10
                ) {
                    Column (
                        grow: 1,
                        frame: (Dimension::percent(56), 130),
                        min_width: 250,
                        gap: 6,
                        align: AlignItems::Stretch
                    ) {
                        Text ("Live paragraph", font: UI, font_size: 12, text_color: MUTED)
                        View (grow: 1, height: 78) {
                            Text (
                                id: "typography_live_sample",
                                LIVE_SAMPLE,
                                left: 0,
                                top: 0,
                                width: ${ model.width() },
                                height: 78,
                                font_stack: mixed_stack(),
                                font_size: ${ model.ppem() },
                                text_color: TEXT,
                                paragraph: ${ live_paragraph(model.wrap(), model.align(), model.overflow()) }
                            ) [
                                CaretOverlay {
                                    model: model.clone(),
                                    follows_probe: false,
                                },
                            ]
                        }
                        Text (
                            "Blue LTR · violet RTL · lines are authoritative caret stops",
                            font: UI,
                            font_size: 11,
                            text_color: MUTED,
                            paragraph: bounded_paragraph(1)
                        )
                    }
                    Column (
                        grow: 1,
                        frame: (Dimension::percent(40), 100),
                        min_width: 250,
                        gap: 7
                    ) {
                        Row (height: 22, align: AlignItems::Center, gap: 9) {
                            Text ("PPEM", width: 54, font: UI, font_size: 11, text_color: MUTED)
                            Slider (
                                id: "typography_ppem",
                                grow: 1,
                                height: 12,
                                min: Fixed::from_int(10),
                                max: Fixed::from_int(64),
                                value: ${ Fixed::from_int(i32::from(model.ppem())) },
                                track_color: BORDER,
                                fill_color: ACCENT,
                                thumb_color: TEXT
                            ) on ValueChanged {
                                let _ = event.old;
                                model.set_ppem(event.new);
                            }
                            Text (
                                id: "typography_ppem_value",
                                text: ${ format_args!("{}", model.ppem()) },
                                capacity: 2,
                                width: 34,
                                font: UI,
                                font_size: 11,
                                text_color: TEXT
                            )
                        }
                        Row (height: 22, align: AlignItems::Center, gap: 9) {
                            Text ("Width", width: 54, font: UI, font_size: 11, text_color: MUTED)
                            Slider (
                                id: "typography_width",
                                grow: 1,
                                height: 12,
                                min: Fixed::from_int(220),
                                max: Fixed::from_int(560),
                                value: ${ Fixed::from_int(i32::from(model.width())) },
                                track_color: BORDER,
                                fill_color: ACCENT,
                                thumb_color: TEXT
                            ) on ValueChanged {
                                let _ = event.old;
                                model.set_width(event.new);
                            }
                            Text (
                                id: "typography_width_value",
                                text: ${ format_args!("{}", model.width()) },
                                capacity: 3,
                                width: 34,
                                font: UI,
                                font_size: 11,
                                text_color: TEXT
                            )
                        }
                        Row (height: 28, gap: 7) {
                            Button (
                                id: "typography_wrap",
                                text: ${ wrap_label(model.wrap()) },
                                capacity: 8,
                                grow: 1,
                                height: 28,
                                normal_color: PANEL_ALT,
                                pressed_color: RAISED,
                                border: (BORDER, 1),
                                border_radius: 8,
                                font: UI,
                                font_size: 11,
                                text_color: TEXT
                            ) on Tap { model.cycle_wrap(); }
                            Button (
                                id: "typography_align",
                                text: ${ align_label(model.align()) },
                                capacity: 7,
                                grow: 1,
                                height: 28,
                                normal_color: PANEL_ALT,
                                pressed_color: RAISED,
                                border: (BORDER, 1),
                                border_radius: 8,
                                font: UI,
                                font_size: 11,
                                text_color: TEXT
                            ) on Tap { model.cycle_align(); }
                            Button (
                                id: "typography_overflow",
                                text: ${ overflow_label(model.overflow()) },
                                capacity: 8,
                                grow: 1,
                                height: 28,
                                normal_color: PANEL_ALT,
                                pressed_color: RAISED,
                                border: (BORDER, 1),
                                border_radius: 8,
                                font: UI,
                                font_size: 11,
                                text_color: TEXT
                            ) on Tap { model.toggle_overflow(); }
                        }
                    }
                }
            }
        }
    };
    //~focus-end
}

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    crate::gallery::brand::install(app);
    app.with_widget(caret_overlay_view());
    app.with_widget(raster_contour_view());
    app.compose(parent, register_fonts());
    let wave_path = register_path(app.paths());
    let model = app.add_model(TypographyModel::default()).finish();
    app.compose(parent, build_widgets(model, wave_path));
}
