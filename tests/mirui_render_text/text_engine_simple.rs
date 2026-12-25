use std::cell::Cell;
use std::rc::Rc;

use mirui::core::model::SharedValue;
use mirui::core::reactive::flush_signal_dirty;
use mirui::prelude::*;
use mirui::render::font::{
    FontProvider, StaticBitmapFont, StaticBitmapFormat, StaticBitmapGlyph, StaticSparseGlyph,
};
use mirui::render::{RenderError, SwRasterizer};
use mirui::surface::FramebufferAccess;
use mirui::text::{
    FontFeature, TextLayoutBuffer, TextLayoutCapacity, TextLayoutError, TextLayoutLimits,
    WorkspaceCapacity,
};
use mirui::ui::render_system::TextLayoutFailureKind;
use mirui::ui::widgets::{
    FontFeatures, ParagraphStyle, ShapingPolicy, Text, TextAlign, TextDirection, TextEditing,
    TextInput, TextOverflow, TextWrap,
};

use mirui_test_support::alloc_track as tracking_allocator;
use tracking_allocator::tracked_allocations;

const fn make_ascii_table(entries: &[(u8, StaticBitmapGlyph)]) -> [StaticBitmapGlyph; 95] {
    let mut table = [StaticBitmapGlyph::MISSING; 95];
    let mut i = 0;
    while i < entries.len() {
        let (byte, glyph) = entries[i];
        table[(byte - StaticBitmapFont::ASCII_FIRST) as usize] = glyph;
        i += 1;
    }
    table
}

// 4x6 solid A1 glyph pattern + 2x2 dot for ASCII primary font.
static PRIMARY_BITMAP: [u8; 8] = [
    0xF0, 0x90, 0x90, 0xF0, 0x90, 0x90, // 4x6 box
    0xC0, 0xC0, // 2x2 dot / ellipsis
];

static PRIMARY_ASCII: [StaticBitmapGlyph; 95] = make_ascii_table(&[
    (b' ', StaticBitmapGlyph::blank(4)),
    (b'.', StaticBitmapGlyph::new(6, 2, 2, 0, 2, 3)),
    (b'A', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'B', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'C', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'D', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'H', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'e', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'l', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'o', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'W', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 6)),
    (b'r', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
    (b'd', StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5)),
]);

static PRIMARY_SPARSE: [StaticSparseGlyph; 1] = [StaticSparseGlyph::new(
    '\u{2026}',
    StaticBitmapGlyph::new(6, 2, 2, 0, 2, 4),
)];

static PRIMARY_FONT: StaticBitmapFont = StaticBitmapFont::new(
    "ascii-a1",
    8,
    6,
    -2,
    8,
    StaticBitmapFormat::A1,
    &PRIMARY_BITMAP,
    &PRIMARY_ASCII,
)
.with_sparse(&PRIMARY_SPARSE)
.with_notdef(StaticBitmapGlyph::new(0, 4, 6, 0, 6, 5));

// Fallback CJK font covering '中', '文', '测', '试' (sorted by Unicode scalar).
static CJK_BITMAP: [u8; 6] = [0xFC, 0x84, 0xB4, 0xB4, 0x84, 0xFC];

static CJK_SPARSE: [StaticSparseGlyph; 4] = [
    StaticSparseGlyph::new('中', StaticBitmapGlyph::new(0, 6, 6, 0, 6, 8)),
    StaticSparseGlyph::new('文', StaticBitmapGlyph::new(0, 6, 6, 0, 6, 8)),
    StaticSparseGlyph::new('测', StaticBitmapGlyph::new(0, 6, 6, 0, 6, 8)),
    StaticSparseGlyph::new('试', StaticBitmapGlyph::new(0, 6, 6, 0, 6, 8)),
];

static CJK_FALLBACK_FONT: StaticBitmapFont = StaticBitmapFont::new(
    "cjk-a1",
    8,
    6,
    -2,
    8,
    StaticBitmapFormat::A1,
    &CJK_BITMAP,
    &[],
)
.with_sparse(&CJK_SPARSE);

fn static_fonts_with_cjk_fallback() -> FontManager {
    let fonts = FontManager::new(MaxSize::Unbound, Font::from_static_bitmap(&PRIMARY_FONT));
    fonts.add_static(
        FontToken::FALLBACK,
        Font::from_static_bitmap(&CJK_FALLBACK_FONT),
    );
    fonts
}

#[mirui::component]
struct CaretObserver {
    #[depends_on(TextGeometry)]
    source: Entity,
    caret_count: Rc<Cell<Option<usize>>>,
    line_count: Rc<Cell<Option<usize>>>,
    glyph_count: Rc<Cell<Option<usize>>>,
    last_glyph_id: Rc<Cell<Option<u16>>>,
}

#[mirui::view(component = CaretObserver)]
fn caret_observer(
    observer: component!(),
    outputs: res!(mirui::ui::Outputs<TextGeometry>),
    _paint: paint!(),
) {
    if let Some(read) = outputs.get(observer.source) {
        let layout = read.layout();
        observer.caret_count.set(Some(layout.carets().len()));
        observer.line_count.set(Some(layout.lines().len()));
        let total_glyphs: usize = layout
            .lines()
            .iter()
            .flat_map(|line| layout.runs_for(*line).into_iter().flatten())
            .filter_map(|run| layout.glyphs_for(*run))
            .map(<[_]>::len)
            .sum();
        observer.glyph_count.set(Some(total_glyphs));
        let last_glyph = layout
            .lines()
            .last()
            .and_then(|line| layout.runs_for(*line))
            .and_then(|runs| runs.last())
            .and_then(|run| layout.glyphs_for(*run))
            .and_then(|glyphs| glyphs.last())
            .map(|glyph| glyph.glyph_id().value());
        observer.last_glyph_id.set(last_glyph);
    } else {
        observer.caret_count.set(None);
        observer.line_count.set(None);
        observer.glyph_count.set(None);
        observer.last_glyph_id.set(None);
    }
}

#[test]
fn simple_engine_renders_ascii_cjk_fallback_wrapping_and_ellipsis() {
    let mut app = App::builder(FramebufSurface::headless(80, 48))
        .rasterizer(SwRasterizer::BASIC)
        .text_engine(TextEngine::SIMPLE)
        .fonts(static_fonts_with_cjk_fallback())
        .build();
    app.with_widget(caret_observer::view());
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();

    let wrap_lines = Rc::new(Cell::new(None));
    let wrap_carets = Rc::new(Cell::new(None));
    let wrap_glyphs = Rc::new(Cell::new(None));
    let ell_glyphs = Rc::new(Cell::new(None));
    let ell_last = Rc::new(Cell::new(None));
    let ell_lines = Rc::new(Cell::new(None));

    app.compose(root, |cx| {
        ui! {
            Column (width: 80, height: 48) {
                Text (
                    "Hello 中文测试",
                    id: "cjk_wrap",
                    width: 24,
                    text_color: Color::rgb(255, 255, 255),
                    font: FontToken::Default,
                    paragraph: ParagraphStyle {
                        wrap: TextWrap::Word,
                        ..ParagraphStyle::default()
                    }
                )
                Text (
                    "Hello World",
                    id: "ellipsized",
                    width: 20,
                    text_color: Color::rgb(255, 255, 255),
                    paragraph: ParagraphStyle {
                        wrap: TextWrap::Word,
                        max_lines: Some(1),
                        overflow: TextOverflow::Ellipsis,
                        ..ParagraphStyle::default()
                    }
                )
                View (width: 1, height: 1) [
                    CaretObserver {
                        source: id("cjk_wrap"),
                        caret_count: wrap_carets.clone(),
                        line_count: wrap_lines.clone(),
                        glyph_count: wrap_glyphs.clone(),
                        last_glyph_id: Rc::new(Cell::new(None)),
                    },
                ]
                View (width: 1, height: 1) [
                    CaretObserver {
                        source: id("ellipsized"),
                        caret_count: Rc::new(Cell::new(None)),
                        line_count: ell_lines.clone(),
                        glyph_count: ell_glyphs.clone(),
                        last_glyph_id: ell_last.clone(),
                    },
                ]
            }
        }
    });

    app.render().unwrap();
    let pixels = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    let lit = pixels
        .chunks_exact(4)
        .filter(|px| px[0] > 0 || px[1] > 0 || px[2] > 0)
        .count();
    assert!(lit > 0, "ASCII + CJK fallback text must render visible ink");

    // "Hello 中文测试" wraps into multiple lines and emits carets for the observer.
    assert!(wrap_lines.get().unwrap() >= 2);
    assert_eq!(wrap_glyphs.get(), Some(10));
    assert!(wrap_carets.get().unwrap() > 0);

    // "Hello World" in 20 px (5 px/char, 4 px ellipsis) truncates to 1 line ending in U+2026.
    assert_eq!(ell_lines.get(), Some(1));
    let ellipsis_gid = PRIMARY_FONT.map_char('\u{2026}').unwrap().value();
    assert_eq!(ell_last.get(), Some(ellipsis_gid));
    assert!(ell_glyphs.get().unwrap() <= 4);
}

#[test]
fn simple_engine_late_mounted_text_geometry_observer_upgrades_carets() {
    let mut app = App::builder(FramebufSurface::headless(96, 48))
        .text_engine(TextEngine::SIMPLE)
        .fonts(static_fonts_with_cjk_fallback())
        .build();
    app.with_widget(caret_observer::view());
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();

    let (source_a, source_b, observer_entity, carets) = {
        let carets = Rc::new(Cell::new(None));
        let obs_carets = carets.clone();
        app.compose(root, |cx| {
            ui! {
                Column (width: 96, height: 48) {
                    Text ("ABCD", id: "src_a", width: 40)
                    Text ("Hello", id: "src_b", width: 40)
                }
            }
        });
        let a = app.find_by_id("src_a").unwrap();
        let b = app.find_by_id("src_b").unwrap();

        // Frame 1: neither text is observed; layout completes with 0 carets.
        app.render().unwrap();

        // Frame 2: late-mount a brand new `#[depends_on(TextGeometry)]` observer
        // targeting clean `src_a` (exercises `reuse_layout` rejecting `!has_carets`).
        let obs = app.compose(root, |cx| {
            cx.spawn((
                Style::default(),
                CaretObserver {
                    source: a,
                    caret_count: obs_carets,
                    line_count: Rc::new(Cell::new(None)),
                    glyph_count: Rc::new(Cell::new(None)),
                    last_glyph_id: Rc::new(Cell::new(None)),
                },
            ))
        });
        (a, b, obs, carets)
    };
    let _ = source_a;

    app.render_dirty().unwrap();
    // "ABCD" has 4 characters -> 5 caret stops (0..=4).
    assert_eq!(carets.get(), Some(5));

    // Frame 3: retarget existing observer to clean `src_b` on a visual-only frame
    // (no layout dirty markers anywhere on the tree).
    app.world
        .get_mut::<CaretObserver>(observer_entity)
        .unwrap()
        .source = source_b;
    app.render_dirty().unwrap();
    // "Hello" has 5 characters -> 6 caret stops (0..=5).
    assert_eq!(carets.get(), Some(6));
}

#[test]
fn simple_engine_supports_text_editing_with_working_carets() {
    let mut app = App::builder(FramebufSurface::headless(96, 32))
        .text_engine(TextEngine::SIMPLE)
        .fonts(static_fonts_with_cjk_fallback())
        .build();
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();

    app.compose(root, |cx| {
        ui! {
            View (width: 96, height: 32) {
                View (id: "editor", width: 80, height: 24) [
                    TextInput::new(),
                    TextEditing::default().with_text("Hello").unwrap(),
                ]
            }
        }
    });

    app.render().unwrap();
    let editor = app.find_by_id("editor").unwrap();
    app.focus(editor);
    app.render_dirty().unwrap();

    // Typing appends at the active caret and renders without error under SIMPLE.
    app.send_input(mirui::surface::InputEvent::TextCommitted(
        TextCommitted::new("W"),
    ));
    app.tick();
    app.render_dirty().unwrap();
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read(|text| assert_eq!(text, "HelloW"));
}

#[test]
fn simple_engine_fails_closed_for_unsupported_features_and_preserves_engine_across_reconfigs() {
    let build = || {
        App::builder(FramebufSurface::headless(96, 48))
            .text_engine(TextEngine::SIMPLE)
            .fonts(static_fonts_with_cjk_fallback())
            .build()
    };

    let assert_unsupported = |mut app: App<_>, text: Text| {
        let root = app.spawn_root().id();
        app.compose(root, |cx| cx.spawn(text));
        assert_eq!(app.render(), Err(RenderError::TextLayout));
        assert_eq!(
            app.last_text_layout_failure().map(|f| f.kind),
            Some(TextLayoutFailureKind::Text(
                TextLayoutError::UnsupportedCapability
            ))
        );
    };

    // RTL direction, Arabic text, combining marks, ZWJ, Justify, ShapingPolicy::Required, FontFeatures.
    assert_unsupported(
        build(),
        Text::new("Hello").with_paragraph(ParagraphStyle {
            direction: TextDirection::RightToLeft,
            ..ParagraphStyle::default()
        }),
    );
    assert_unsupported(build(), Text::label("مرحبا"));
    assert_unsupported(build(), Text::label("e\u{0301}"));
    assert_unsupported(build(), Text::label("A\u{200D}B"));
    assert_unsupported(
        build(),
        Text::new("Hello World").with_paragraph(ParagraphStyle {
            align: TextAlign::Justify,
            ..ParagraphStyle::default()
        }),
    );
    assert_unsupported(
        build(),
        Text::new("Hello").with_paragraph(ParagraphStyle {
            shaping: ShapingPolicy::Required,
            ..ParagraphStyle::default()
        }),
    );
    static FEATURES: [FontFeature; 1] = [FontFeature::new(*b"liga", 1)];
    assert_unsupported(
        build(),
        Text::new("Hello").with_paragraph(ParagraphStyle {
            features: FontFeatures::borrowed(&FEATURES).unwrap(),
            ..ParagraphStyle::default()
        }),
    );

    // TextPath fails closed with UnsupportedCapability under SIMPLE.
    {
        let mut app = build();
        let mut path = Path::new();
        path.move_to(Point::new(0, 16)).line_to(Point::new(80, 16));
        let path_id = app.paths().insert(path).unwrap();
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            cx.spawn((Text::label("Hello"), TextPath::new(path_id)))
        });
        assert_eq!(app.render(), Err(RenderError::TextLayout));
        assert_eq!(
            app.last_text_layout_failure().map(|f| f.kind),
            Some(TextLayoutFailureKind::Text(
                TextLayoutError::UnsupportedCapability
            ))
        );
    }

    // `handle_memory_warning` (trim_memory), `set_text_layout_limits`, and
    // `require_text_layout_capacity` + `prepare_text_layout` all preserve SIMPLE.
    {
        let mut app = build();
        app.set_text_layout_limits(TextLayoutLimits::EMBEDDED.with_cache_bytes(16 * 1024))
            .unwrap();
        app.require_text_layout_capacity(TextLayoutCapacity {
            layout_slots: 4,
            measurements: 4,
            lines: 8,
            runs: 8,
            glyphs: 32,
            carets: 0,
            workspace: WorkspaceCapacity::default(),
        })
        .unwrap();
        app.prepare_text_layout().unwrap();
        app.handle_memory_warning();

        let root = app.spawn_root().id();
        app.compose(root, |cx| cx.spawn(Text::label("مرحبا")));
        assert_eq!(app.render(), Err(RenderError::TextLayout));
        assert_eq!(
            app.last_text_layout_failure().map(|f| f.kind),
            Some(TextLayoutFailureKind::Text(
                TextLayoutError::UnsupportedCapability
            ))
        );
    }
}

#[model]
struct BranchMode {
    #[observe]
    selected: u8,
}

#[model]
impl BranchMode {
    fn select(&mut self, selected: u8) {
        self.selected = selected;
    }
}

#[test]
fn simple_engine_bounded_cache_allocates_zero_workspace_zero_carets_and_zero_render_allocs() {
    let capacity = TextLayoutCapacity {
        layout_slots: 4,
        measurements: 4,
        lines: 8,
        runs: 16,
        glyphs: 32,
        carets: 0,
        // Large workspace counts would exceed the 4 KiB budget under FULL,
        // proving SIMPLE reserves 0 TextWorkspace bytes.
        workspace: WorkspaceCapacity {
            runs: 512,
            glyphs: 1_024,
            scratch_glyphs: 1_024,
            lines: 128,
        },
    };
    let tight_limits = TextLayoutLimits::EMBEDDED.with_cache_bytes(4 * 1024);

    // Confirm FULL rejects this budget because of TextWorkspace.
    assert!(matches!(
        App::builder(FramebufSurface::headless(64, 32))
            .config(
                AppConfig::mcu_standard()
                    .text_layout_limits(tight_limits)
                    .text_layout_capacity(capacity),
            )
            .text_engine(TextEngine::FULL)
            .try_build(),
        Err(AppConfigError::Text(TextLayoutError::CacheBudget { .. }))
    ));

    // Under SIMPLE, the exact same configuration succeeds with 0 workspace bytes and 0 carets.
    let mut app = App::builder(FramebufSurface::headless(64, 32))
        .rasterizer(SwRasterizer::BASIC)
        .fonts(static_fonts_with_cjk_fallback())
        .config(
            AppConfig::mcu_standard()
                .text_layout_limits(tight_limits)
                .text_layout_capacity(capacity),
        )
        .text_engine(TextEngine::SIMPLE)
        .try_build()
        .unwrap();

    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    let mode = app.add_model(BranchMode { selected: 0 }).finish();
    let selection = mode.share();
    app.compose(root, |cx| {
        ui! {
            Column (width: Dimension::px(64), height: Dimension::px(32)) {
                Text ("AB", id: "hdr", text_color: Color::rgb(255, 255, 255))
                match ${ selection.selected() } {
                    0 => {
                        Text ("CD", id: "a", text_color: Color::rgb(255, 255, 255))
                    }
                    _ => {
                        Text ("Hello", id: "b", text_color: Color::rgb(255, 255, 255))
                    }
                }
            }
        }
    });

    app.render().unwrap();
    let initial = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();

    // Switching branches must perform 0 heap allocations during render_dirty.
    assert_eq!(
        tracked_allocations(|| {
            mode.select(1);
            flush_signal_dirty(&mut app.world);
            app.render_dirty().unwrap();
        }),
        0
    );
    let switched = app
        .backend
        .framebuffer()
        .read_pixels()
        .unwrap()
        .bytes()
        .to_vec();
    assert_ne!(switched, initial);

    // Exceeding the 32-glyph bounded output buffer reports Capacity(Glyphs)
    // (2 retained "AB" + 5 retained "Hello" + 40 new 'A' glyphs = 47).
    let target = app.find_by_id("b").unwrap();
    app.world
        .get_mut::<Text>(target)
        .unwrap()
        .set_content("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    assert_eq!(app.render_dirty(), Err(RenderError::TextLayout));
    assert_eq!(
        app.last_text_layout_failure().map(|f| f.kind),
        Some(TextLayoutFailureKind::Text(TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::Glyphs,
            required: 47,
            capacity: 32,
        }))
    );
}
