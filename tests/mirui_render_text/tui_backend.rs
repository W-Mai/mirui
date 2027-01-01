use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mirui::app::App;
use mirui::app::plugins::KeyboardFocusPlugin;
use mirui::input::event::focus::Focusable;
use mirui::input::event::input::{InputEvent, KEY_TAB, KeyModifiers, PhysicalKey};
use mirui::render::backends::tui::TuiRendererFactory;
use mirui::render::command::{DrawCommand, Paint};
use mirui::render::factory::FullFrameFactory;
use mirui::render::path::Path;
use mirui::render::raster::FillRule;
use mirui::render::renderer::{DrawRequest, RenderError, Renderer};
use mirui::render::text_style::UnderlineStyle;
use mirui::surface::{
    CellMetrics, MemoryTuiSurface, TuiColor, TuiFallback, TuiGraphics, TuiOptions,
    TuiSurfaceBuilder,
};
use mirui::types::{Color, Fixed, Point, Rect, Transform, Viewport};
use mirui::ui;
use mirui::ui::text_input::{CursorShape, TextInputCaret};
use mirui::ui::theme::{ColorToken, Theme};
use mirui::ui::widgets::{ParagraphStyle, TabSize, Text, TextEditing, TextSpan};

#[test]
fn headless_tui_renders_cjk_emoji_spans_and_tabs_with_auto_fonts() {
    // Notice: ZERO `.fonts(...)` call! `TuiRendererFactory::default_fonts()` auto-installs
    // `TerminalFontProvider`.
    let mut app = App::new(MemoryTuiSurface::new(48, 8));
    let root = app
        .spawn_root()
        .direction(mirui::ui::layout::FlexDirection::Column)
        .id();

    let spans = vec![
        TextSpan::new(0..6).color(ColorToken::Primary).bold(),
        TextSpan::new(7..11).italic(),
        TextSpan::new(12..16).undercurl(ColorToken::Error),
    ];

    app.compose(root, |cx| {
        cx.spawn(
            Text::build("pub fn main oops")
                .style(mirui::ui::Style::default())
                .paragraph(ParagraphStyle::label_start().with_tab_size(TabSize::spaces(4)))
                .spans(spans),
        );
        cx.spawn(
            Text::build("你好世界 👍🏽 👨‍👩‍👧‍👦 🇨🇳 1️⃣ e\u{0301}")
                .style(mirui::ui::Style::default())
                .paragraph(ParagraphStyle::label_start()),
        );
        cx.spawn(
            Text::build("a\tb\tcd\te")
                .style(mirui::ui::Style::default())
                .paragraph(ParagraphStyle::label_start().with_tab_size(TabSize::spaces(4))),
        );
    });

    app.render().unwrap();
    assert_eq!(app.last_text_layout_failure(), None, "text layout failed");
    let surface = &app.backend;
    let plain_dbg = surface.to_plain_text();
    assert_eq!(
        surface.row_text(0),
        "pub fn main oops",
        "full grid:\n{plain_dbg}"
    );
    // Row 0 cell 0 ('p') is bold; cell 7 ('m') is italic; cell 12 ('o') has curly underline!
    assert!(surface.grid().get(0, 0).unwrap().style().is_bold());
    assert!(surface.grid().get(7, 0).unwrap().style().is_italic());
    let err_cell = surface.grid().get(12, 0).unwrap();
    assert_eq!(
        err_cell.style().underline_spec().map(|u| u.style),
        Some(UnderlineStyle::Curly)
    );
    let ansi = String::from_utf8_lossy(surface.ansi_output());
    assert!(
        ansi.contains("4:3"),
        "expected curly undercurl CSI 4:3 in ANSI output"
    );
    assert!(
        ansi.contains("58:2::"),
        "expected ITU T.416 underline RGB CSI 58:2:: in ANSI output"
    );

    // Row 1: full CJK + complex Emoji clusters preserved intact!
    assert_eq!(surface.row_text(1), "你好世界 👍🏽 👨‍👩‍👧‍👦 🇨🇳 1️⃣ e\u{0301}");
    // '你' is wide (cols 0..2), '好' starts at col 2!
    assert_eq!(surface.grid().get(0, 1).unwrap().symbol(), "你");
    assert_eq!(surface.grid().get(0, 1).unwrap().width(), 2);
    assert_eq!(surface.grid().get(1, 1).unwrap().width(), 0);
    assert_eq!(surface.grid().get(2, 1).unwrap().symbol(), "好");

    // Row 2: TabSize::spaces(4): 'a' @ 0, 'b' @ 4, 'cd' @ 8..10, 'e' @ 12!
    assert_eq!(surface.grid().get(0, 2).unwrap().symbol(), "a");
    assert_eq!(surface.grid().get(4, 2).unwrap().symbol(), "b");
    assert_eq!(surface.grid().get(8, 2).unwrap().symbol(), "c");
    assert_eq!(surface.grid().get(12, 2).unwrap().symbol(), "e");

    // Idle frame must emit 0 ANSI bytes!
    app.render().unwrap();
    assert!(
        app.backend.last_ansi_frame().is_empty(),
        "second unchanged render must emit 0 bytes"
    );
}

#[test]
fn native_1x1_ui_macro_widgets_borders_and_focus_work_out_of_the_box() {
    let flush_count = Arc::new(AtomicUsize::new(0));
    let fc = flush_count.clone();
    let surface = MemoryTuiSurface::builder(36, 12)
        .on_flush(move |_grid, _ansi| {
            fc.fetch_add(1, Ordering::Relaxed);
        })
        .build();

    let mut app = App::builder(surface)
        .plugin(KeyboardFocusPlugin::new())
        .build();
    let root = app.spawn_root().id();

    app.compose(root, |cx| {
        ui! {
            Column () {
                Row () {
                    View (
                        frame: (12, 3),
                        padding: mirui::ui::layout::Padding::horizontal(1),
                        border_width: 1,
                        border_color: ColorToken::Outline
                    ) {
                        Text ("Left")
                    }
                    View (
                        frame: (12, 3),
                        padding: mirui::ui::layout::Padding::horizontal(1),
                        border_width: 1,
                        border_color: ColorToken::Outline
                    ) {
                        Text ("Right")
                    }
                }
                Button (id: "ok_btn", text: "OK") [
                    Focusable,
                ]
                TextInput (id: "edit", border_width: 0)
                Switch (on: true, frame: (4, 1))
                TabBar (count: 2, frame: (10, 1))
            }
        }
    });
    let edit = app.world.find_by_id("edit").unwrap();
    app.world
        .get_mut::<TextEditing>(edit)
        .unwrap()
        .set_text("vim")
        .unwrap();
    app.world
        .insert(edit, TextInputCaret::new().with_shape(CursorShape::Block));

    app.render().unwrap();
    assert!(flush_count.load(Ordering::Relaxed) >= 1);
    let plain = app.backend.to_plain_text();
    assert!(
        plain.contains("Left") && plain.contains("Right"),
        "grid:\n{plain}"
    );
    assert!(plain.contains("OK"), "grid:\n{plain}");
    assert!(plain.contains("vim"), "grid:\n{plain}");
    assert!(
        plain.contains('┌') && plain.contains('┘'),
        "expected box-drawing borders in:\n{plain}"
    );

    // Focus TextInput via Tab x2 -> hardware cursor shape syncs to Block!
    let tab = InputEvent::Key {
        physical: Some(PhysicalKey::Tab),
        code: KEY_TAB,
        pressed: true,
        modifiers: Some(KeyModifiers::default()),
        repeat: Some(false),
    };
    app.send_input(tab.clone());
    app.render().unwrap();
    app.send_input(tab);
    app.render().unwrap();
    assert_eq!(app.backend.cursor_shape(), Some(CursorShape::Block));
    assert!(app.backend.cursor_position().is_some());
}

#[test]
fn box_drawing_junction_merging_connects_adjacent_borders() {
    let mut surface = MemoryTuiSurface::builder(12, 6).merge_borders(true).build();
    let mut factory = TuiRendererFactory::new(surface.options());
    let viewport = Viewport::new(12, 6, Fixed::ONE);
    {
        let mut r = factory.make(&mut surface, &viewport);
        let clip = Rect::new(0, 0, 12, 6);
        let c1 = DrawCommand::Border {
            area: Rect::new(0, 0, 5, 4),
            transform: Transform::IDENTITY,
            quad: None,
            color: Color::rgb(255, 255, 255),
            width: Fixed::ONE,
            radius: Fixed::ZERO,
            opa: 255,
        };
        let c2 = DrawCommand::Border {
            area: Rect::new(4, 0, 5, 4),
            transform: Transform::IDENTITY,
            quad: None,
            color: Color::rgb(255, 255, 255),
            width: Fixed::ONE,
            radius: Fixed::ZERO,
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&c1, clip)).unwrap();
        r.draw_request(&DrawRequest::new(&c2, clip)).unwrap();
    }
    mirui::surface::Surface::end_flush(&mut surface).unwrap();
    assert_eq!(surface.grid().get(4, 0).unwrap().symbol(), "┬");
    assert_eq!(surface.grid().get(4, 3).unwrap().symbol(), "┴");
}

#[test]
fn subcell_halfblock_braille_placeholder_and_strict_fallback() {
    let mut tri = Path::new();
    tri.move_to(Point::new(Fixed::from_int(0), Fixed::from_int(0)))
        .line_to(Point::new(Fixed::from_int(8), Fixed::from_int(0)))
        .line_to(Point::new(Fixed::from_int(8), Fixed::from_int(4)))
        .close();
    let paint = Paint::Color(Color::rgb(255, 80, 40));
    let cmd = DrawCommand::FillPath {
        path: &tri,
        transform: Transform::IDENTITY,
        paint: &paint,
        opa: 255,
        fill_rule: FillRule::NonZero,
    };
    let clip = Rect::new(0, 0, 10, 6);
    let vp = Viewport::new(10, 6, Fixed::ONE);

    // 1) HalfBlock -> produces '▀' or coloured cells.
    let mut hb = MemoryTuiSurface::builder(10, 6)
        .graphics(TuiGraphics::HalfBlock)
        .build();
    let mut f_hb = TuiRendererFactory::new(hb.options());
    f_hb.make(&mut hb, &vp)
        .draw_request(&DrawRequest::new(&cmd, clip))
        .unwrap();
    mirui::surface::Surface::end_flush(&mut hb).unwrap();
    let hb_has_red = (0..6).any(|r| {
        (0..10).any(|c| {
            let cell = hb.grid().get(c, r).unwrap();
            cell.fg().r > 180 || cell.bg().r > 180
        })
    });
    assert!(hb_has_red, "HalfBlock must rasterize filled triangle");

    // 2) Braille -> produces Unicode Braille characters U+2801..=U+28FF.
    let mut br = MemoryTuiSurface::builder(10, 6)
        .graphics(TuiGraphics::Braille)
        .build();
    let mut f_br = TuiRendererFactory::new(br.options());
    f_br.make(&mut br, &vp)
        .draw_request(&DrawRequest::new(&cmd, clip))
        .unwrap();
    mirui::surface::Surface::end_flush(&mut br).unwrap();
    let br_plain = br.to_plain_text();
    assert!(
        br_plain
            .chars()
            .any(|ch| ('\u{2801}'..='\u{28FF}').contains(&ch)),
        "Braille must emit U+2801..=U+28FF dots, got:\n{br_plain}"
    );

    // 3) Strict -> returns RenderError::Unsupported!
    let mut st = MemoryTuiSurface::builder(10, 6)
        .fallback(TuiFallback::Strict)
        .build();
    let mut f_st = TuiRendererFactory::new(st.options());
    let err = f_st
        .make(&mut st, &vp)
        .draw_request(&DrawRequest::new(&cmd, clip))
        .unwrap_err();
    assert!(matches!(err, RenderError::Unsupported(_)));
}

#[test]
fn virtual_px_mode_monochrome_and_while_suspended_hooks() {
    let opts = TuiOptions::new()
        .metrics(CellMetrics::VIRTUAL_8X16)
        .color(TuiColor::Monochrome);
    let mut app = App::builder(MemoryTuiSurface::builder(20, 6).tui(opts).build())
        .theme(Theme::monochrome())
        .build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        cx.spawn(Text::build("MonoVirtual"));
    });
    app.render().unwrap();
    assert!(app.backend.to_plain_text().contains("MonoVirtual"));
    let ansi = String::from_utf8_lossy(app.backend.ansi_output());
    assert!(
        !ansi.contains("38;2;") && !ansi.contains("48;2;"),
        "Monochrome surface must emit zero RGB SGR codes"
    );

    // Panic-safe while_suspended invokes Surface::on_suspend -> closure -> Surface::on_resume!
    assert!(!app.backend.is_suspended());
    let val = app.while_suspended(|| 42);
    assert_eq!(val, 42);
    assert!(!app.backend.is_suspended());
    // Resume invalidated front grid -> next render emits full redraw cleanly.
    app.render().unwrap();
    assert!(!app.backend.last_ansi_frame().is_empty());
}

#[test]
fn focused_one_row_controls_preserve_text_and_cell_native_caret_preserves_glyph() {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use mirui::app::plugins::KeyboardFocusPlugin;
    use mirui::input::event::focus::Focusable;
    use mirui::input::event::input::KEY_TAB;
    use mirui::prelude::*;
    use mirui::surface::InputEvent;
    use mirui::ui::layout::FlexDirection;
    use mirui::ui::widgets::{TextDocument, TextEditing, TextSelection};

    let queue: Rc<RefCell<VecDeque<InputEvent>>> = Rc::new(RefCell::new(VecDeque::new()));
    let q_poll = Rc::clone(&queue);
    let surface = MemoryTuiSurface::builder(40, 8)
        .input(move || q_poll.borrow_mut().pop_front())
        .build();
    let mut app = App::builder(surface)
        .plugin(KeyboardFocusPlugin::new())
        .build();
    let doc = app.add_model(TextDocument::new()).finish();
    let mut editing = TextEditing::new(doc)
        .with_text("你好ab")
        .expect("initial text");
    // Place caret directly over wide CJK '好' to verify 1x1 cell-native caret does not erase it.
    let _ = editing.set_selection(TextSelection {
        anchor: "你".len(),
        cursor: "你".len(),
    });
    let root = app.spawn_root().direction(FlexDirection::Column).id();
    app.compose(root, move |cx| {
        ui! {
            Column (gap: 1) {
                TextInput (height: 1, border_width: 0) [
                    editing,
                ]
                Button ("Palette") [
                    Focusable,
                ]
            }
        };
    });

    app.tick();
    app.render().unwrap();

    // Tab #1 -> focus 1-row TextInput: must keep "你好ab" (never overwrite with '─') AND
    // must keep '好' intact under the 1x1 cell-native software caret, with focus underline!
    queue.borrow_mut().push_back(InputEvent::Key {
        code: KEY_TAB,
        pressed: true,
        repeat: Some(false),
        physical: None,
        modifiers: None,
    });
    app.tick();
    app.render().unwrap();
    let plain_input = app.backend.to_plain_text();
    assert!(
        plain_input.contains("你好ab"),
        "1-row focused TextInput & cell-native caret must preserve all text including CJK under cursor:\n{plain_input}"
    );
    assert!(
        !plain_input.contains("──"),
        "1-row focus border must not scribble box lines over TextInput text:\n{plain_input}"
    );
    let has_ul_on_input = (0..8).any(|r| {
        (0..40).any(|c| {
            let cell = app.backend.grid().get(c, r).unwrap();
            cell.symbol() == "好" && cell.style().underline_spec().is_some()
        })
    });
    assert!(
        has_ul_on_input,
        "1-row focused TextInput cells must carry focus underline styling"
    );

    // Tab #2 -> focus 1-row Button("Palette"): must keep "Palette" readable AND underlined!
    queue.borrow_mut().push_back(InputEvent::Key {
        code: KEY_TAB,
        pressed: true,
        repeat: Some(false),
        physical: None,
        modifiers: None,
    });
    app.tick();
    app.render().unwrap();
    let plain_btn = app.backend.to_plain_text();
    assert!(
        plain_btn.contains("Palette"),
        "1-row focused Button must keep its label text intact:\n{plain_btn}"
    );
    let has_ul_on_btn = (0..8).any(|r| {
        (0..40).any(|c| {
            let cell = app.backend.grid().get(c, r).unwrap();
            cell.symbol() == "P" && cell.style().underline_spec().is_some()
        })
    });
    assert!(
        has_ul_on_btn,
        "1-row focused Button label cells must inherit focus underline styling"
    );
}

#[test]
fn rounded_fill_and_layered_halfblock_preserve_corners_and_subpixels() {
    use mirui::render::backends::tui::TuiRendererFactory;
    use mirui::render::command::DrawCommand;
    use mirui::render::factory::FullFrameFactory;
    use mirui::render::renderer::{DrawRequest, Renderer};
    use mirui::surface::TuiGraphics;
    use mirui::types::{Color, Fixed, Point, Rect, Transform, Viewport};

    let mut surf = MemoryTuiSurface::builder(10, 6)
        .graphics(TuiGraphics::HalfBlock)
        .build();
    let mut factory = TuiRendererFactory::new(surf.options());
    let vp = Viewport::new(10, 6, Fixed::ONE);
    let clip = Rect::new(0, 0, 10, 6);

    // 1) Draw dark backdrop, then a rounded blue circle (DrawCommand::Fill with radius = 2).
    let bg = Color::rgb(30, 30, 40);
    let blue = Color::rgb(80, 160, 255);
    let red = Color::rgb(255, 60, 60);
    {
        let mut r = factory.make(&mut surf, &vp);
        let fill_bg = DrawCommand::Fill {
            area: Rect::new(0, 0, 10, 6),
            transform: Transform::IDENTITY,
            quad: None,
            color: bg,
            radius: Fixed::ZERO,
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&fill_bg, clip)).unwrap();

        // FillCircle lowers to DrawCommand::Fill with radius = r; corners must be rounded (not solid blue!).
        let fill_circle = DrawCommand::Fill {
            area: Rect::new(2, 1, 4, 4),
            transform: Transform::IDENTITY,
            quad: None,
            color: blue,
            radius: Fixed::from_int(2),
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&fill_circle, clip))
            .unwrap();

        // Layer a red horizontal line along the TOP half of row 0, then a second line on the BOTTOM
        // half of row 0 at a different x — top half of existing '▀' cells must NOT be erased!
        let top_line = DrawCommand::Line {
            p1: Point::new(Fixed::ZERO, Fixed::from_f32(0.25)),
            p2: Point::new(Fixed::from_int(9), Fixed::from_f32(0.25)),
            transform: Transform::IDENTITY,
            color: red,
            width: Fixed::from_f32(0.5),
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&top_line, clip)).unwrap();
        let bot_line = DrawCommand::Line {
            p1: Point::new(Fixed::from_int(2), Fixed::from_f32(0.75)),
            p2: Point::new(Fixed::from_int(6), Fixed::from_f32(0.75)),
            transform: Transform::IDENTITY,
            color: blue,
            width: Fixed::from_f32(0.5),
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&bot_line, clip)).unwrap();
    }
    mirui::surface::Surface::end_flush(&mut surf).unwrap();

    // Outer corner cell (2, 1) of the rounded circle must be half-block / softened, NOT full opaque blue!
    let corner = surf.grid().get(2, 1).unwrap();
    let center = surf.grid().get(3, 2).unwrap();
    assert!(
        center.bg().b > 200,
        "Circle interior should be solid blue, got {:?}",
        center.bg()
    );
    assert!(
        corner.bg() != blue || corner.fg() != blue || corner.symbol() == "▀",
        "Rounded Fill corner must not render as a sharp solid-blue rectangle: sym={:?} fg={:?} bg={:?}",
        corner.symbol(),
        corner.fg(),
        corner.bg()
    );

    // At cell (4, 0): top half should still have red from top_line AND bottom half should have blue from bot_line!
    let layered = surf.grid().get(4, 0).unwrap();
    let (top_c, bot_c) = match layered.symbol() {
        "▀" => (layered.fg(), layered.bg()),
        "▄" => (layered.bg(), layered.fg()),
        other => panic!("Expected half-block glyph '▀' or '▄', got {other:?}"),
    };
    assert!(
        top_c.r > 180 && bot_c.b > 180,
        "Layered HalfBlock must preserve top red ({top_c:?}) while compositing bottom blue ({bot_c:?})"
    );
}

#[test]
fn canvas_view_box_renders_round_circle_and_merges_layers_in_halfblock_and_braille() {
    use mirui::prelude::*;
    use mirui::surface::{CellMetrics, TuiGraphics};
    use mirui::ui::widgets::Canvas;

    let bg = Color::rgb(30, 30, 40);
    let blue = Color::rgb(80, 150, 255);
    let rim = Color::rgb(160, 230, 255);

    // 1) HalfBlock on Native 1x1 (pixel_aspect = 0.5): circle must be 1:1 round in 24x10 subpixels.
    {
        let mut app = App::builder(
            MemoryTuiSurface::builder(24, 5)
                .graphics(TuiGraphics::HalfBlock)
                .build(),
        )
        .build();
        let root = app.spawn_root().bg_color(bg).id();
        app.compose(root, |cx| {
            ui! {
                Canvas (id: "hb", frame: (24, 5), bg_color: bg, view_box: (240, 100))
            };
        });
        let e = app.world.find_by_id("hb").unwrap();
        let canvas = app.world.get_mut::<Canvas>(e).unwrap();
        canvas.fill_circle(120, 50, 38, blue);
        canvas.stroke_circle(120, 50, 38, 10, rim);
        app.render().unwrap();

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (usize::MAX, 0usize, usize::MAX, 0usize);
        for row in 0..5u16 {
            for col in 0..24u16 {
                let cell = app.backend.grid().get(col, row).unwrap();
                let (top, bot) = match cell.symbol() {
                    "▀" => (cell.fg(), cell.bg()),
                    "▄" => (cell.bg(), cell.fg()),
                    _ => (cell.bg(), cell.bg()),
                };
                if top.b > 140 {
                    min_x = min_x.min(usize::from(col));
                    max_x = max_x.max(usize::from(col));
                    min_y = min_y.min(usize::from(row) * 2);
                    max_y = max_y.max(usize::from(row) * 2);
                }
                if bot.b > 140 {
                    min_x = min_x.min(usize::from(col));
                    max_x = max_x.max(usize::from(col));
                    min_y = min_y.min(usize::from(row) * 2 + 1);
                    max_y = max_y.max(usize::from(row) * 2 + 1);
                }
            }
        }
        let w_sub = max_x.saturating_sub(min_x) + 1;
        let h_sub = max_y.saturating_sub(min_y) + 1;
        assert!(
            w_sub >= 6 && h_sub >= 6 && (w_sub as i32 - h_sub as i32).abs() <= 1,
            "HalfBlock view_box circle must be ~1:1 round in subpixels, got {w_sub}x{h_sub}"
        );
    }

    // 2) Braille on Native 1x1 (pixel_aspect = 0.5): 48x20 dots must be round AND layered
    //    stroke_circle over fill_circle must keep interior dots solid (no hollow moat!).
    {
        let mut app = App::builder(
            MemoryTuiSurface::builder(24, 5)
                .graphics(TuiGraphics::Braille)
                .build(),
        )
        .build();
        let root = app.spawn_root().bg_color(bg).id();
        app.compose(root, |cx| {
            ui! {
                Canvas (id: "br", frame: (24, 5), bg_color: bg, view_box: (240, 100))
            };
        });
        let e = app.world.find_by_id("br").unwrap();
        let canvas = app.world.get_mut::<Canvas>(e).unwrap();
        canvas.fill_circle(120, 50, 38, blue);
        canvas.stroke_circle(120, 50, 38, 10, rim);
        app.render().unwrap();

        const BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
        let mut dots = [[false; 48]; 20];
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (usize::MAX, 0usize, usize::MAX, 0usize);
        for row in 0..5u16 {
            for col in 0..24u16 {
                let sym = app.backend.grid().get(col, row).unwrap().symbol();
                if let Some(ch) = sym.chars().next()
                    && ('\u{2800}'..='\u{28FF}').contains(&ch)
                {
                    let mask = (ch as u32 - 0x2800) as u8;
                    for (ry, bits_row) in BITS.iter().enumerate() {
                        for (rx, &bit) in bits_row.iter().enumerate() {
                            if (mask & bit) != 0 {
                                let dx = usize::from(col) * 2 + rx;
                                let dy = usize::from(row) * 4 + ry;
                                dots[dy][dx] = true;
                                min_x = min_x.min(dx);
                                max_x = max_x.max(dx);
                                min_y = min_y.min(dy);
                                max_y = max_y.max(dy);
                            }
                        }
                    }
                }
            }
        }
        let w_dots = max_x.saturating_sub(min_x) + 1;
        let h_dots = max_y.saturating_sub(min_y) + 1;
        assert!(
            w_dots >= 14 && h_dots >= 14 && (w_dots as i32 - h_dots as i32).abs() <= 2,
            "Braille view_box circle must be ~1:1 round in 48x20 dots, got {w_dots}x{h_dots}"
        );
        // Every interior dot well inside radius 7.6 (dist <= 5.0 from center (23.5, 9.5)) must stay lit.
        for (dy, row_dots) in dots.iter().enumerate() {
            for (dx, &lit) in row_dots.iter().enumerate() {
                let fx = dx as f32 - 23.5;
                let fy = dy as f32 - 9.5;
                if fx * fx + fy * fy <= 25.0 {
                    assert!(
                        lit,
                        "Braille interior dot ({dx},{dy}) was erased by layered stroke_circle"
                    );
                }
            }
        }
    }

    // 3) VIRTUAL_8X16 (pixel_aspect = 1.0): must NOT double-compensate!
    {
        let mut app = App::builder(
            MemoryTuiSurface::builder(24, 5)
                .metrics(CellMetrics::VIRTUAL_8X16)
                .graphics(TuiGraphics::HalfBlock)
                .build(),
        )
        .build();
        let root = app.spawn_root().bg_color(bg).id();
        app.compose(root, |cx| {
            ui! {
                Canvas (id: "virt", frame: (192, 80), bg_color: bg, view_box: (240, 100))
            };
        });
        let e = app.world.find_by_id("virt").unwrap();
        let canvas = app.world.get_mut::<Canvas>(e).unwrap();
        canvas.fill_circle(120, 50, 38, blue);
        app.render().unwrap();

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (usize::MAX, 0usize, usize::MAX, 0usize);
        for row in 0..5u16 {
            for col in 0..24u16 {
                let cell = app.backend.grid().get(col, row).unwrap();
                let (top, bot) = match cell.symbol() {
                    "▀" => (cell.fg(), cell.bg()),
                    "▄" => (cell.bg(), cell.fg()),
                    _ => (cell.bg(), cell.bg()),
                };
                if top.b > 140 {
                    min_x = min_x.min(usize::from(col));
                    max_x = max_x.max(usize::from(col));
                    min_y = min_y.min(usize::from(row) * 2);
                    max_y = max_y.max(usize::from(row) * 2);
                }
                if bot.b > 140 {
                    min_x = min_x.min(usize::from(col));
                    max_x = max_x.max(usize::from(col));
                    min_y = min_y.min(usize::from(row) * 2 + 1);
                    max_y = max_y.max(usize::from(row) * 2 + 1);
                }
            }
        }
        let w_sub = max_x.saturating_sub(min_x) + 1;
        let h_sub = max_y.saturating_sub(min_y) + 1;
        assert!(
            w_sub >= 6 && h_sub >= 6 && (w_sub as i32 - h_sub as i32).abs() <= 1,
            "VIRTUAL_8X16 view_box circle must stay ~1:1 round without double-compensation, got {w_sub}x{h_sub}"
        );
    }
}

#[test]
fn tui_halfblock_small_viewbox_fill_rects_avoid_fixed_inverse_underflow() {
    use mirui::ui::widgets::{Canvas, CanvasFit};

    let bg = Color::rgb(30, 30, 46);
    let bar_color = Color::rgb(88, 166, 255);
    let mut app = App::builder(
        MemoryTuiSurface::builder(24, 6)
            .graphics(TuiGraphics::HalfBlock)
            .build(),
    )
    .build();
    let root = app.spawn_root().bg_color(bg).id();
    app.compose(root, |cx| {
        ui! {
            Canvas (
                id: "hist",
                frame: (22, 4),
                bg_color: bg,
                view_box: (240, 48),
                fit: CanvasFit::Stretch
            )
        };
    });
    let e = app.world.find_by_id("hist").unwrap();
    let canvas = app.world.get_mut::<Canvas>(e).unwrap();
    // 8 histogram bars matching a 240x48 view_box mapped onto 22x4 HalfBlock cells
    // (scale ~0.092 x 0.167, where Q24.8 tf.inverse() determinant underflows).
    for (idx, h) in [12, 18, 28, 40, 46, 32, 20, 14].iter().enumerate() {
        let x = 4 + (idx as i32) * 29;
        let y = 48 - *h;
        canvas.fill_rect(x, y, 22, *h, bar_color);
    }
    app.render().unwrap();

    let mut lit_half_pixels = 0usize;
    let mut lit_cols = [false; 22];
    for row in 0..4u16 {
        for col in 0..22u16 {
            let cell = app.backend.grid().get(col, row).unwrap();
            let (top, bot) = match cell.symbol() {
                "▀" => (cell.fg(), cell.bg()),
                "▄" => (cell.bg(), cell.fg()),
                _ => (cell.bg(), cell.bg()),
            };
            if top.b > 140 {
                lit_half_pixels += 1;
                lit_cols[usize::from(col)] = true;
            }
            if bot.b > 140 {
                lit_half_pixels += 1;
                lit_cols[usize::from(col)] = true;
            }
        }
    }
    let covered_cols = lit_cols.iter().filter(|&&c| c).count();
    assert!(
        lit_half_pixels >= 40 && covered_cols >= 12,
        "HalfBlock small-viewBox histogram bars must rasterize instead of underflowing, got {lit_half_pixels} half-pixels across {covered_cols} cols"
    );
}

#[test]
fn tui_braille_keeps_unscaled_ui_widgets_whole_cell_while_canvas_uses_braille() {
    use mirui::ui::widgets::{Canvas, CanvasFit};

    let bg = Color::rgb(20, 22, 32);
    let accent = Color::rgb(88, 166, 255);
    let mut app = App::builder(
        MemoryTuiSurface::builder(24, 8)
            .graphics(TuiGraphics::Braille)
            .build(),
    )
    .build();
    let root = app.spawn_root().bg_color(bg).id();
    app.compose(root, |cx| {
        ui! {
            Column () {
                // Fractional width (0.53 * 20 = 10.6 cells) must stay solid cells, NOT Braille dots.
                ProgressBar (frame: (20, 1), value: Fixed::from_ratio(53, 100))
                Canvas (
                    id: "plot",
                    frame: (20, 4),
                    bg_color: bg,
                    view_box: (200, 40),
                    fit: CanvasFit::Stretch
                )
            }
        };
    });
    let e = app.world.find_by_id("plot").unwrap();
    let canvas = app.world.get_mut::<Canvas>(e).unwrap();
    canvas.fill_rect(20, 8, 160, 24, accent);
    app.render().unwrap();

    // Row 0: ProgressBar must contain ZERO Braille characters (U+2800..=U+28FF) and have filled cells.
    let mut filled_bar_cols = 0usize;
    for col in 0..20u16 {
        let cell = app.backend.grid().get(col, 0).unwrap();
        let ch = cell.symbol().chars().next().unwrap_or(' ');
        assert!(
            !('\u{2800}'..='\u{28FF}').contains(&ch),
            "unscaled ProgressBar at col {col} must not turn into Braille dot `{ch}`"
        );
        if cell.bg() != bg {
            filled_bar_cols += 1;
        }
    }
    assert!(
        filled_bar_cols >= 10,
        "ProgressBar should still draw solid filled cells, got {filled_bar_cols}"
    );

    // Rows 1..5: Scaled Canvas::view_box MUST rasterize using Braille dots.
    let mut braille_cells = 0usize;
    for row in 1..5u16 {
        for col in 0..20u16 {
            let cell = app.backend.grid().get(col, row).unwrap();
            if cell
                .symbol()
                .chars()
                .next()
                .is_some_and(|ch| ('\u{2800}'..='\u{28FF}').contains(&ch))
            {
                braille_cells += 1;
            }
        }
    }
    assert!(
        braille_cells >= 20,
        "scaled Canvas::view_box should render in Braille dots, got {braille_cells}"
    );
}

#[test]
fn tui_native_odd_centered_one_row_focused_button_stays_single_row() {
    use mirui::ui::layout::{AlignItems, JustifyContent};

    // 30-row viewport centering an 11-row card places child rows on `.5` coordinates
    // (e.g. y = 14.5, h = 1.0). Native UI fills, focus borders, and glyphs must snap
    // to a single row with focus underline rather than expanding into a 2-row box border.
    let mut app = App::builder(MemoryTuiSurface::new(40, 30))
        .plugin(KeyboardFocusPlugin::default())
        .build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (
                grow: Fixed::ONE,
                justify: JustifyContent::Center,
                align: AlignItems::Center
            ) {
                Column (
                    frame: (28, 11),
                    justify: JustifyContent::Center,
                    align: AlignItems::Center,
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1)
                ) {
                    Button ("Telemetry") [
                        Focusable,
                    ]
                }
            }
        };
    });
    assert!(app.focus_next().is_some());
    app.render().unwrap();

    let grid = app.backend.grid();
    let mut label_rows = Vec::new();
    for row in 0..30u16 {
        let line: String = (0..40u16)
            .map(|col| grid.get(col, row).unwrap().symbol())
            .collect();
        if line.contains("Telemetry") {
            label_rows.push(row);
        }
    }
    assert_eq!(
        label_rows.len(),
        1,
        "centered 1-row button label must appear on exactly 1 row, found rows {label_rows:?}"
    );
    let btn_row = label_rows[0];
    let mut underlined_chars = 0usize;
    let mut box_border_chars = 0usize;
    for col in 1..39u16 {
        let cell = grid.get(col, btn_row).unwrap();
        let sym = cell.symbol();
        if "Telemetry".contains(sym)
            && sym != " "
            && cell.style().underline_spec().map(|u| u.style) == Some(UnderlineStyle::Single)
        {
            underlined_chars += 1;
        }
        // Only check interior of the modal card (skip the modal's own left/right outer border).
        if (8..32).contains(&col) && matches!(sym, "┌" | "┐" | "└" | "┘" | "─" | "│") {
            box_border_chars += 1;
        }
    }
    assert_eq!(
        underlined_chars, 9,
        "focused 1-row button must keep Single underline across all 9 chars of `Telemetry`, got {underlined_chars}"
    );
    assert_eq!(
        box_border_chars, 0,
        "focused 1-row button on odd-parity center must NOT expand to a 2-row box border on row {btn_row}"
    );
}

#[test]
fn tui_local_clipboard_copy_paste_roundtrip() {
    use mirui::input::event::input::{KEY_A, KEY_C, KEY_RIGHT, KEY_V};
    use mirui::ui::widgets::TextDocument;

    let mut app = App::builder(MemoryTuiSurface::new(32, 4))
        .plugin(KeyboardFocusPlugin::default())
        .build();
    let doc = app.add_model(TextDocument::new()).finish();
    let root = app.spawn_root().id();
    let editing = TextEditing::new(doc.clone())
        .with_text("hi 你好")
        .expect("initial text");
    app.compose(root, |cx| {
        ui! {
            TextInput (id: "ed", frame: (24, 1)) [
                editing,
                Focusable,
            ]
        };
    });
    assert!(app.focus_next().is_some());
    app.render().unwrap();

    // Select all (`Ctrl/Cmd+A`), copy (`Ctrl/Cmd+C`), move to end (`Right`), paste (`Ctrl/Cmd+V`).
    #[cfg(target_os = "macos")]
    let accel = KeyModifiers {
        meta: true,
        ..KeyModifiers::default()
    };
    #[cfg(not(target_os = "macos"))]
    let accel = KeyModifiers {
        control: true,
        ..KeyModifiers::default()
    };

    for (code, physical, modifiers) in [
        (KEY_A, Some(PhysicalKey::KeyA), Some(accel)),
        (KEY_C, Some(PhysicalKey::KeyC), Some(accel)),
        (KEY_RIGHT, Some(PhysicalKey::ArrowRight), None),
        (KEY_V, Some(PhysicalKey::KeyV), Some(accel)),
    ] {
        app.send_input(InputEvent::Key {
            code,
            physical,
            pressed: true,
            modifiers,
            repeat: Some(false),
        });
        assert!(!app.tick());
    }

    assert_eq!(app.backend.clipboard_text(), Some("hi 你好"));
    let text = doc.read(|s| s.chars().collect::<String>());
    assert_eq!(text, "hi 你好hi 你好");
}

#[test]
fn tui_overlay_outline_paints_over_children_without_merging_into_borders() {
    let surface = MemoryTuiSurface::builder(20, 6).build();
    let mut app = App::builder(surface)
        .plugin(KeyboardFocusPlugin::new())
        .build();
    let root = app.spawn_root().id();

    app.compose(root, |cx| {
        ui! {
            Row () {
                View (
                    frame: (8, 4),
                    border: (ColorToken::Outline, 1)
                ) {
                    Text ("A")
                }
                View (
                    id: "outlined",
                    frame: (8, 4),
                    border: (ColorToken::Outline, 1),
                    outline: (ColorToken::Primary, 2)
                ) {
                    View (frame: (8, 4), bg_color: ColorToken::SurfaceVariant)
                }
            }
        }
    });

    app.render().unwrap();
    let plain = app.backend.to_plain_text();
    // Outlined panel uses heavy box-drawing (`┏`/`┓`/`┗`/`┛`) painted AFTER its child,
    // and `OverlayKind::Frame` disables junction merging so corners remain clean `┏`/`┛`.
    assert!(
        plain.contains('┏') && plain.contains('┛'),
        "expected heavy overlay outline over child in:\n{plain}"
    );
    assert!(
        !plain.contains('┣')
            && !plain.contains('┫')
            && !plain.contains('┳')
            && !plain.contains('┻'),
        "overlay outline must not merge junctions with adjacent borders:\n{plain}"
    );
}

const FOCUS_TABLE_ROWS: [(&str, &str, u8); 6] = [
    ("api-gw", "RUN", 42),
    ("auth", "RUN", 18),
    ("cache", "RUN", 61),
    ("db-main", "WARN", 84),
    ("ingest", "RUN", 53),
    ("metrics", "IDLE", 9),
];

#[mirui::compose]
fn focus_svc_row(item: model!(mirui::ui::widgets::ListItem)) -> mirui::ecs::Entity {
    use mirui::prelude::*;
    use mirui::ui::widgets::TextAlign;

    let (name, st, cpu) = FOCUS_TABLE_ROWS
        .get(item.index() as usize)
        .copied()
        .unwrap_or(("", "", 0));
    ui! {
        Row (
            height: 1,
            bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
        ) {
            Text (name)
            Text (st)
            Text (
                format!("{cpu}%"),
                paragraph: ParagraphStyle::label().with_align(TextAlign::End)
            )
        }
    }
}

#[mirui::event]
fn make_focus_svc_row(event: event!(mirui::ui::widgets::table::CreateRow)) -> mirui::ecs::Entity {
    ui! {
        focus_svc_row (event.item.clone())
    }
}

#[mirui::compose]
fn focus_bordered_row(item: model!(mirui::ui::widgets::ListItem)) -> mirui::ecs::Entity {
    use mirui::prelude::*;
    ui! {
        Row (height: 1) {
            Text (format!("svc-{}", item.index()))
        }
    }
}

#[mirui::event]
fn make_focus_bordered_row(
    event: event!(mirui::ui::widgets::table::CreateRow),
) -> mirui::ecs::Entity {
    ui! {
        focus_bordered_row (event.item.clone())
    }
}

#[test]
fn tui_focused_borderless_tabbar_preserves_labels_and_indicator() {
    use mirui::input::event::focus::focus_entity;
    use mirui::input::event::input::PointerKind;
    use mirui::prelude::*;
    use mirui::surface::PointerButton;
    use mirui::ui::widgets::TabBar;

    let mut app = App::builder(MemoryTuiSurface::new(60, 4))
        .plugin(KeyboardFocusPlugin::new().with_escape_blur(true))
        .theme(Theme::dark())
        .build();
    let root = app.spawn_root().bg_color(ColorToken::Surface).id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: Fixed::ONE) {
                TabBar (
                    id: "tabs",
                    height: 2,
                    count: 3,
                    selected: 0,
                    indicator_height: Fixed::ONE,
                    indicator_color: ColorToken::Primary
                ) [
                    Focusable,
                ] {
                    Text (
                        "[1] Telemetry",
                        grow: Fixed::ONE,
                        height: 1,
                        paragraph: ParagraphStyle::label()
                    )
                    Text (
                        "[2] Code",
                        grow: Fixed::ONE,
                        height: 1,
                        paragraph: ParagraphStyle::label()
                    )
                    Text (
                        "[3] Tasks",
                        grow: Fixed::ONE,
                        height: 1,
                        paragraph: ParagraphStyle::label()
                    )
                }
                Button (id: "other", text: "Other") [
                    Focusable,
                ]
            }
        }
    });
    app.render().unwrap();

    // Tap the second tab (`x = 28, y = 0`): switches selection AND focuses `TabBar`.
    app.send_input(InputEvent::PointerDown {
        id: 1,
        kind: PointerKind::Mouse,
        x: Fixed::from_int(28),
        y: Fixed::ZERO,
        button: PointerButton::Primary,
    });
    app.send_input(InputEvent::PointerUp {
        id: 1,
        kind: PointerKind::Mouse,
        x: Fixed::from_int(28),
        y: Fixed::ZERO,
        button: PointerButton::Primary,
    });
    app.tick();
    let tabs = app.world.find_by_id("tabs").unwrap();
    assert_eq!(
        app.world.get::<TabBar>(tabs).unwrap().selected,
        1,
        "tapping middle tab must select tab 1"
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(tabs),
        "tapping focusable TabBar must focus it"
    );
    app.render_dirty().unwrap();

    let row0 = app.backend.row_text(0);
    assert!(
        row0.contains("[1] Telemetry") && row0.contains("[2] Code") && row0.contains("[3] Tasks"),
        "focused borderless 2-row TabBar must preserve all tab labels, got row 0: {row0:?}"
    );
    let plain = app.backend.to_plain_text();
    for ch in ['┌', '┐', '└', '┘', '│'] {
        assert!(
            !plain.contains(ch),
            "focused borderless TabBar must not draw box-drawing `{ch}` over labels:\n{plain}"
        );
    }

    let grid = app.backend.grid();
    let theme = Theme::dark();
    let surface_bg = theme.resolve(ColorToken::Surface);
    let primary_hovered =
        theme.resolve_in(ColorToken::Primary, mirui::ui::theme::WidgetState::Hovered);
    let outline_fg = theme.resolve_in(ColorToken::Outline, mirui::ui::theme::WidgetState::Hovered);
    // Row 0 carries focus underline & subtle focus tint.
    let cell_row0 = grid.get(5, 0).unwrap();
    assert_eq!(
        cell_row0.style().underline_spec().map(|u| u.style),
        Some(UnderlineStyle::Single),
        "focused borderless 2-row TabBar row 0 should show focus underline"
    );
    assert_ne!(
        cell_row0.bg(),
        surface_bg,
        "focused borderless 2-row TabBar row 0 should show subtle focus tint"
    );
    // Row 1 renders the crisp sliding heavy bar (`━`) on top of the muted hairline track (`─`)
    // with clean `Surface` background (never a clunky full-row solid fill block!).
    let heavy_indicator_cells = (0..60u16)
        .filter(|&col| {
            let cell = grid.get(col, 1).unwrap();
            cell.symbol() == "━" && cell.fg() == primary_hovered && cell.bg() == surface_bg
        })
        .count();
    let hairline_track_cells = (0..60u16)
        .filter(|&col| {
            let cell = grid.get(col, 1).unwrap();
            cell.symbol() == "─" && cell.fg() == outline_fg && cell.bg() == surface_bg
        })
        .count();
    assert!(
        heavy_indicator_cells >= 18,
        "row 1 active indicator must render sleek `━` bar in Primary, got {heavy_indicator_cells} cells"
    );
    assert!(
        hairline_track_cells >= 36,
        "row 1 inactive track must render subtle `─` hairline in Outline, got {hairline_track_cells} cells"
    );

    // Move focus away via `render_dirty()` and verify bit-for-bit parity with full `render()`.
    let snapshot_tabs = |grid: mirui::surface::CellGrid<'_>| -> Vec<_> {
        (0..4u16)
            .flat_map(|r| {
                (0..60u16).map(move |c| {
                    let cell = grid.get(c, r).unwrap();
                    (
                        cell.symbol().to_string(),
                        cell.fg(),
                        cell.bg(),
                        cell.style(),
                    )
                })
            })
            .collect()
    };
    let other = app.world.find_by_id("other").unwrap();
    assert!(focus_entity(&mut app.world, other));
    app.render_dirty().unwrap();
    let dirty_snapshot = snapshot_tabs(app.backend.grid());
    app.render().unwrap();
    let full_snapshot = snapshot_tabs(app.backend.grid());
    assert_eq!(
        dirty_snapshot, full_snapshot,
        "dirty render after TabBar blur must match full render cell-for-cell"
    );
}

#[test]
fn tui_focused_borderless_table_preserves_header_rows_and_scrollbar() {
    use std::borrow::Cow;

    use mirui::input::event::focus::focus_entity;
    use mirui::input::event::scroll::ScrollOffset;
    use mirui::prelude::*;
    use mirui::ui::widgets::TextAlign;

    let mut app = App::builder(MemoryTuiSurface::new(40, 8))
        .plugin(KeyboardFocusPlugin::new())
        .theme(Theme::dark())
        .build();
    let root = app.spawn_root().bg_color(ColorToken::Surface).id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: Fixed::ONE) {
                Table (
                    id: "tbl",
                    width: 40,
                    height: 6,
                    columns: Cow::<
                        [TableColumn],
                    >::Owned(
                        vec![
                            TableColumn::fill("SERVICE", 1).with_min_width(10).sortable(),
                            TableColumn::px("STATE", 6).sortable(), TableColumn::px("CPU", 5)
                            .with_align(TextAlign::End).sortable(),
                        ],
                    ),
                    items: FOCUS_TABLE_ROWS.len() as u32,
                    row_height: 1,
                    header_height: 1
                ) [
                    Focusable,
                    ListSelection::single().with_active(Some(ListKey::Index(4))),
                    Scrollbar::vertical(),
                ] on CreateRow(make_focus_svc_row::callback())
                Button (id: "other", text: "Other") [
                    Focusable,
                ]
            }
        }
    });
    app.render().unwrap();
    let tbl = app.world.find_by_id("tbl").unwrap();
    // Scroll down by 1 row so visible rows are auth..=metrics and focus Table.
    app.world.get_mut::<ScrollOffset>(tbl).unwrap().y = Fixed::ONE;
    app.world.invalidate_visual(tbl);
    app.render().unwrap();
    assert!(focus_entity(&mut app.world, tbl));
    app.render_dirty().unwrap();

    // Row 0: header text must remain 100% intact (never replaced by `┌──┐`) and subtly focus-tinted.
    let header = app.backend.row_text(0);
    assert!(
        header.contains("SERVICE") && header.contains("STATE") && header.contains("CPU"),
        "focused borderless Table must preserve header row, got: {header:?}"
    );
    let theme = Theme::dark();
    assert_ne!(
        app.backend.grid().get(0, 0).unwrap().bg(),
        theme.resolve(ColorToken::SurfaceVariant),
        "focused borderless Table header should carry subtle focus background tint"
    );

    // Rows 1..=5: first column must keep full row names (never overwritten by `│` or `└──┘`).
    for (row_idx, expected_name) in [
        (1u16, "auth"),
        (2, "cache"),
        (3, "db-main"),
        (4, "ingest"),
        (5, "metrics"),
    ] {
        let line = app.backend.row_text(row_idx);
        assert!(
            line.starts_with(expected_name),
            "focused borderless Table row {row_idx} must start with {expected_name:?}, got: {line:?}"
        );
    }

    // Rightmost column (`col = 39`) must keep the vertical scrollbar intact!
    let scrollbar_cells = (1..6u16)
        .filter(|&row| {
            matches!(
                app.backend.grid().get(39, row).unwrap().symbol(),
                "┃" | "│" | "█" | "▓" | "▒" | "░"
            )
        })
        .count();
    assert!(
        scrollbar_cells >= 4,
        "focused borderless Table must preserve vertical scrollbar in col 39, got {scrollbar_cells} cells"
    );

    // Bottom row (`row = 5`) shows focus underline WITHOUT background tinting (never mimics selection).
    let bot_cell = app.backend.grid().get(0, 5).unwrap();
    assert_eq!(
        bot_cell.style().underline_spec().map(|u| u.style),
        Some(UnderlineStyle::Single),
        "focused borderless Table bottom row should carry focus underline"
    );
    assert_eq!(
        bot_cell.bg(),
        theme.resolve(ColorToken::Surface),
        "focused borderless Table bottom row must not acquire background tint"
    );

    // Zero box-drawing corners anywhere in the borderless table!
    let plain = app.backend.to_plain_text();
    for corner in ['┌', '┐', '└', '┘'] {
        assert!(
            !plain.contains(corner),
            "focused borderless Table must not stamp corner `{corner}`:\n{plain}"
        );
    }

    // Focus gain AND blur via `render_dirty()` must match full `render()` cell-for-cell.
    let snapshot = |grid: &mirui::surface::CellGrid<'_>| -> Vec<_> {
        (0..8u16)
            .flat_map(|r| {
                (0..40u16).map(move |c| {
                    let cell = grid.get(c, r).unwrap();
                    (
                        cell.symbol().to_string(),
                        cell.fg(),
                        cell.bg(),
                        cell.style(),
                    )
                })
            })
            .collect()
    };
    let focused_dirty = snapshot(&app.backend.grid());
    app.render().unwrap();
    assert_eq!(
        focused_dirty,
        snapshot(&app.backend.grid()),
        "dirty render on borderless Table focus gain must match full render"
    );

    let other = app.world.find_by_id("other").unwrap();
    assert!(focus_entity(&mut app.world, other));
    app.render_dirty().unwrap();
    let blurred_dirty = snapshot(&app.backend.grid());
    app.render().unwrap();
    assert_eq!(
        blurred_dirty,
        snapshot(&app.backend.grid()),
        "dirty render on borderless Table blur must clear focus accent cleanly"
    );
}

#[test]
fn tui_focused_borderless_multiline_input_preserves_text_while_bordered_table_keeps_box_ring() {
    use std::borrow::Cow;

    use mirui::input::event::focus::focus_entity;
    use mirui::prelude::*;
    use mirui::ui::widgets::{TextDocument, TextEditing};

    let mut app = App::builder(MemoryTuiSurface::new(36, 10))
        .plugin(KeyboardFocusPlugin::new())
        .theme(Theme::dark())
        .build();
    let doc = app.add_model(TextDocument::new()).finish();
    let editing = TextEditing::new(doc)
        .with_text("alpha\nbeta\ngamma")
        .expect("3 lines");
    let root = app.spawn_root().bg_color(ColorToken::Surface).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: Fixed::ONE, gap: 1) {
                TextInput (
                    id: "multi_ed",
                    lines: 1,
                    max_rows: 3,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border_width: 0
                ) [
                    editing,
                ]
                Table (
                    id: "bordered_tbl",
                    width: 24,
                    height: 5,
                    border: (ColorToken::Outline, 1),
                    columns: Cow::<[TableColumn]>::Owned(vec![TableColumn::fill("NAME", 1),]),
                    items: 3u32,
                    row_height: 1,
                    header_height: 1
                ) [
                    Focusable,
                    ListSelection::single(),
                ] on CreateRow(make_focus_bordered_row::callback())
            }
        }
    });
    app.render().unwrap();

    // 1. Focusing borderless 3-row auto-grown TextInput preserves ALL 3 lines!
    let ed = app.world.find_by_id("multi_ed").unwrap();
    assert!(focus_entity(&mut app.world, ed));
    app.render().unwrap();
    assert!(app.backend.row_text(0).contains("alpha"));
    assert!(app.backend.row_text(1).contains("beta"));
    assert!(app.backend.row_text(2).contains("gamma"));
    for row in 0..3u16 {
        let line = app.backend.row_text(row);
        assert!(
            !line.contains('┌') && !line.contains('└') && !line.contains('│'),
            "focused borderless multi-line TextInput row {row} must not contain box border: {line:?}"
        );
    }

    // 2. Focusing bordered Table (`border_width: 1`) STILL paints crisp focus-colored box border!
    let tbl = app.world.find_by_id("bordered_tbl").unwrap();
    assert!(focus_entity(&mut app.world, tbl));
    app.render().unwrap();
    let focus_color = Theme::dark().resolve(ColorToken::Focus);
    let tl = app.backend.grid().get(0, 4).unwrap();
    assert_eq!(tl.symbol(), "┌", "bordered Table must keep top-left corner");
    assert_eq!(
        tl.fg(),
        focus_color,
        "focused bordered Table must recolor its reserved box border to ColorToken::Focus"
    );
    assert!(app.backend.row_text(5).contains("NAME"));
    assert!(app.backend.row_text(6).contains("svc-0"));
}

#[test]
fn pixel_backends_rotated_projective_styled_glyphs_canvas_stretch_and_scene_border_overlay() {
    use mirui::prelude::*;
    use mirui::render::backends::scene::SceneRenderer;
    use mirui::render::renderer::{DrawRequest, OverlayKind, Renderer};
    use mirui::render::scene::codec::{decode_scene, encode_scene};
    use mirui::render::scene::record::ResourceResolver;
    use mirui::render::scene::{ResourceRef, Scene, SceneOp};
    use mirui::render::text_style::UnderlineStyle;
    use mirui::surface::FramebufferAccess;
    use mirui::types::{Transform, Transform3D};
    use mirui::ui::widgets::{
        Canvas, CanvasFit, TextSpan, TextUnderline, WidgetTransform, WidgetTransform3D,
    };

    // 1. SwRenderer rotated + projective styled GlyphRun (bold + italic + undercurl) + TextSpan::bg
    //    and Canvas::view_box CanvasFit::Stretch must paint cleanly without panicking.
    let bg = Color::rgb(12, 14, 18);
    let mut app = App::headless(160, 100);
    let root = app.spawn_root().bg_color(bg).id();
    let spans = vec![
        TextSpan::new(0..6)
            .color(Color::rgb(255, 220, 80))
            .bg(Color::rgb(40, 60, 120))
            .bold()
            .italic()
            .with_underline(TextUnderline {
                style: UnderlineStyle::Curly,
                color: Some(Color::rgb(255, 60, 60).into()),
            }),
    ];
    let rot_2d = WidgetTransform(Transform::rotate_deg(Fixed::from_int(12)));
    let rot_3d = WidgetTransform3D(Transform3D::rotate_y_deg(Fixed::from_int(20)));
    app.compose(root, move |cx| {
        ui! {
            Column (width: 160, height: 100, gap: 4, bg_color: bg) {
                Text ("Styled", spans: spans.clone()) [
                    rot_2d,
                ]
                Text ("Proj3D", spans: spans) [
                    rot_3d,
                ]
                Canvas (
                    id: "stretch_c",
                    frame: (60, 24),
                    bg_color: bg,
                    view_box: (120, 48),
                    fit: CanvasFit::Stretch
                )
            }
        }
    });
    let ce = app.world.find_by_id("stretch_c").unwrap();
    app.world
        .get_mut::<Canvas>(ce)
        .unwrap()
        .fill_rect(10, 8, 100, 32, Color::rgb(60, 200, 140));
    app.render().unwrap();

    let fb = app.backend.framebuffer();
    let px = fb.read_pixels().unwrap();
    let non_bg = px
        .bytes()
        .chunks_exact(4)
        .filter(|c| c[0] != bg.r || c[1] != bg.g || c[2] != bg.b)
        .count();
    assert!(
        non_bg > 150,
        "Rotated/projective styled GlyphRun + TextSpan::bg + Canvas Stretch must paint pixels, got {non_bg}"
    );
    drop(px);
    drop(fb);

    // 2. SceneOp::Border { overlay } round-trips cleanly through Scene recording -> MIRX -> Scene!
    struct DummyResolver;
    impl ResourceResolver for DummyResolver {
        fn resolve_font(&mut self, _: &mirui::render::font::Font) -> ResourceRef {
            ResourceRef::Index(0)
        }
        fn resolve_texture(&mut self, _: &mirui::render::texture::Texture<'_>) -> ResourceRef {
            ResourceRef::Index(0)
        }
    }
    let mut scene = Scene::new();
    let mut resolver = DummyResolver;
    let mut rec = SceneRenderer::new(&mut scene, &mut resolver);
    let border_cmd = mirui::render::command::DrawCommand::Border {
        area: Rect::new(2, 2, 40, 20),
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(120, 200, 255),
        width: Fixed::ONE,
        radius: Fixed::from_int(4),
        opa: 255,
    };
    rec.draw_request(
        &DrawRequest::new(&border_cmd, Rect::new(0, 0, 64, 64))
            .with_overlay(OverlayKind::FocusAccent),
    )
    .unwrap();
    assert!(matches!(
        scene.ops.first(),
        Some(SceneOp::Border {
            overlay: OverlayKind::FocusAccent,
            ..
        })
    ));
    let encoded = encode_scene(&scene.ops).unwrap();
    let roundtrip = decode_scene(&encoded).unwrap();
    assert!(matches!(
        roundtrip.first(),
        Some(SceneOp::Border {
            overlay: OverlayKind::FocusAccent,
            ..
        })
    ));
}

#[test]
fn tui_rounded_overlay_punches_kitty_and_translucent_rounded_blit_renders() {
    use mirui::render::command::{CompositeMode, DrawCommand};
    use mirui::render::renderer::{DrawRequest, Renderer};
    use mirui::render::texture::{ColorFormat, Texture};
    use mirui::types::{Point, Viewport};
    use mirui::ui::layout::Position;
    use mirui::ui::widgets::Canvas;

    // 1. Opaque rounded card (`border_radius > 0`) drawn over a Kitty Canvas must punch Kitty pixels.
    {
        let bg = Color::rgb(18, 20, 28);
        let mut app = App::builder(
            MemoryTuiSurface::builder(30, 12)
                .graphics(TuiGraphics::Kitty)
                .build(),
        )
        .build();
        let root = app.spawn_root().bg_color(bg).id();
        app.compose(root, |cx| {
            ui! {
                Stack (frame: (30, 12)) {
                    Canvas (id: "k_bg", frame: (30, 12), bg_color: bg, view_box: (300, 120))
                    View (
                        id: "rounded_card",
                        position: Position::Absolute,
                        left: 4,
                        top: 1,
                        width: 22,
                        height: 10,
                        border_radius: 2,
                        bg_color: Color::rgb(45, 50, 70)
                    )
                }
            }
        });
        let ce = app.world.find_by_id("k_bg").unwrap();
        // Paint strictly inside the opaque interior of the rounded card (cols 8..22, rows 3..9).
        app.world.get_mut::<Canvas>(ce).unwrap().fill_rect(
            80,
            30,
            140,
            60,
            Color::rgb(60, 180, 255),
        );
        app.render().unwrap();

        // Because the opaque rounded card covers every pixel of the Kitty canvas rect,
        // `downsample_half_block` must punch the Kitty image and evict it completely!
        let bytes = app.backend.last_ansi_frame();
        assert!(
            !bytes.windows(6).any(|w| w == b"\x1b_Ga=T"),
            "Opaque rounded card covering Kitty canvas must punch & evict the Kitty image"
        );
        let cell = app.backend.grid().get(12, 5).unwrap();
        assert_eq!(cell.bg(), Color::rgb(45, 50, 70));

        // Now hide the rounded card -> Kitty image MUST reappear cleanly!
        let card = app.world.find_by_id("rounded_card").unwrap();
        app.world.insert(card, mirui::ui::Hidden);
        app.world.mark_subtree_dirty(root);
        app.render().unwrap();
        let bytes2 = app.backend.last_ansi_frame();
        assert!(
            bytes2.windows(6).any(|w| w == b"\x1b_Ga=T"),
            "Hiding rounded card must reveal the Kitty canvas image"
        );
    }

    // 2. Translucent & rounded Blit (`opa < 255`, `radius > 0`) must render pixels on TUI
    //    instead of silently failing `SwRenderer::validate_affine_draw`.
    {
        static SOLID_RED: [u8; 4 * 4 * 4] = [
            240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40,
            255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80,
            40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240, 80, 40, 255, 240,
            80, 40, 255, 240, 80, 40, 255,
        ];
        let tex = Texture::from_static(&SOLID_RED, 4, 4, ColorFormat::RGBA8888).unwrap();
        let mut hb = MemoryTuiSurface::builder(20, 10)
            .graphics(TuiGraphics::HalfBlock)
            .build();
        let vp = Viewport::new(20, 10, Fixed::ONE);
        let clip = Rect::new(0, 0, 20, 10);
        let cmd = DrawCommand::Blit {
            pos: Point::new(Fixed::from_int(2), Fixed::from_int(1)),
            size: Point::new(Fixed::from_int(16), Fixed::from_int(8)),
            transform: Transform::IDENTITY,
            quad: None,
            texture: &tex,
            src_rect: None,
            opa: 180,
            radius: Fixed::from_int(2),
            composite: CompositeMode::SourceOver,
        };
        let mut factory = TuiRendererFactory::new(hb.options());
        factory
            .make(&mut hb, &vp)
            .draw_request(&DrawRequest::new(&cmd, clip))
            .unwrap();
        mirui::surface::Surface::end_flush(&mut hb).unwrap();

        let mut warm_cells = 0usize;
        for row in 1..9u16 {
            for col in 2..18u16 {
                let c = hb.grid().get(col, row).unwrap();
                if c.fg().r > 100 || c.bg().r > 100 {
                    warm_cells += 1;
                }
            }
        }
        assert!(
            warm_cells >= 20,
            "Translucent rounded Blit on TUI must rasterize visible pixels, got {warm_cells}"
        );

        // 3. Non-axis-aligned / negatively-scaled Blit with `radius > 0` AND non-`SourceOver`
        //    `CompositeMode` must fold into `quad` cleanly without hitting `SwRenderer`'s
        //    `unimplemented!()` panic in `draw_transformed`.
        let rotated_tf = Transform::translate(Fixed::from_int(10), Fixed::from_int(5))
            .compose(&Transform::scale(Fixed::from_int(-1), Fixed::ONE))
            .compose(&Transform::rotate_deg(Fixed::from_int(20)))
            .compose(&Transform::translate(
                Fixed::from_int(-10),
                Fixed::from_int(-5),
            ));
        let rotated_cmd = DrawCommand::Blit {
            pos: Point::new(Fixed::from_int(4), Fixed::from_int(2)),
            size: Point::new(Fixed::from_int(12), Fixed::from_int(6)),
            transform: rotated_tf,
            quad: None,
            texture: &tex,
            src_rect: None,
            opa: 220,
            radius: Fixed::from_int(2),
            composite: CompositeMode::Multiply,
        };
        let mut hb2 = MemoryTuiSurface::builder(20, 10)
            .graphics(TuiGraphics::HalfBlock)
            .build();
        let mut factory2 = TuiRendererFactory::new(hb2.options());
        factory2
            .make(&mut hb2, &vp)
            .draw_request(&DrawRequest::new(&rotated_cmd, clip))
            .unwrap();
        mirui::surface::Surface::end_flush(&mut hb2).unwrap();
    }
}

#[test]
fn tui_cell_native_multi_row_slider_and_progress_bar_reach_full_max() {
    use mirui::input::event::input::{InputEvent, PointerButton, PointerKind};
    use mirui::ui::widgets::{ProgressBar, Slider};

    let mut app = App::builder(MemoryTuiSurface::new(30, 8)).build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (gap: 1) {
                Slider (id: "tall_s", width: 10, height: 2, min: 0, max: 100, value: 0)
                ProgressBar (id: "tui_pb", width: 10, height: 1, value: Fixed::ZERO)
            }
        }
    });
    app.render().unwrap();

    // Click rightmost column (x = 9) of multi-row TUI Slider -> must reach exact max (100).
    for pressed in [true, false] {
        let ev = if pressed {
            InputEvent::PointerDown {
                kind: PointerKind::Mouse,
                id: 1,
                button: PointerButton::Primary,
                x: Fixed::from_int(9),
                y: Fixed::ZERO,
            }
        } else {
            InputEvent::PointerUp {
                kind: PointerKind::Mouse,
                id: 1,
                button: PointerButton::Primary,
                x: Fixed::from_int(9),
                y: Fixed::ZERO,
            }
        };
        app.send_input(ev);
    }
    app.step();
    let s_ent = app.world.find_by_id("tall_s").unwrap();
    assert_eq!(
        app.world.get::<Slider>(s_ent).unwrap().value,
        Fixed::from_int(100),
        "Multi-row TUI Slider clicking rightmost column must reach exact max"
    );

    // Click rightmost column (x = 9, y = 3) of 1-row TUI ProgressBar -> must reach exact 1.0.
    for pressed in [true, false] {
        let ev = if pressed {
            InputEvent::PointerDown {
                kind: PointerKind::Mouse,
                id: 1,
                button: PointerButton::Primary,
                x: Fixed::from_int(9),
                y: Fixed::from_int(3),
            }
        } else {
            InputEvent::PointerUp {
                kind: PointerKind::Mouse,
                id: 1,
                button: PointerButton::Primary,
                x: Fixed::from_int(9),
                y: Fixed::from_int(3),
            }
        };
        app.send_input(ev);
    }
    app.step();
    let pb_ent = app.world.find_by_id("tui_pb").unwrap();
    assert_eq!(
        app.world.get::<ProgressBar>(pb_ent).unwrap().value,
        Fixed::ONE,
        "1-row TUI ProgressBar clicking rightmost column must reach 1.0"
    );
}

#[test]
fn tui_transparent_bg_and_monochrome_light_theme_work_end_to_end() {
    // 1. `transparent_bg(true)` omits root Surface RGB (emits SGR 49) while keeping card fills.
    let surface = MemoryTuiSurface::builder(32, 8)
        .color(TuiColor::TrueColor)
        .transparent_bg(true)
        .build();
    let mut app = App::builder(surface).theme(Theme::dark()).build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (gap: 1) {
                Text ("RootLine")
                View (bg_color: ColorToken::SurfaceVariant, width: 12, height: 1) {
                    Text ("Card")
                }
            }
        }
    });
    app.render().unwrap();
    let dark = Theme::dark();
    let surface = dark.resolve(ColorToken::Surface);
    let surface_var = dark.resolve(ColorToken::SurfaceVariant);
    let surface_sgr = format!("48;2;{};{};{}", surface.r, surface.g, surface.b);
    let surface_var_sgr = format!("48;2;{};{};{}", surface_var.r, surface_var.g, surface_var.b);
    let ansi = String::from_utf8_lossy(app.backend.ansi_output());
    assert!(
        ansi.contains("49m") && !ansi.contains(&surface_sgr),
        "transparent_bg(true) must emit SGR 49 instead of dark Surface RGB: {ansi:?}"
    );
    assert!(
        ansi.contains(&surface_var_sgr),
        "transparent_bg(true) must preserve explicit SurfaceVariant card fill: {ansi:?}"
    );

    // 2. `Theme::light()` under `TuiColor::Monochrome` (`NO_COLOR`) keeps Surface un-reversed
    //    and emphasizes contrasting Primary fills with SGR 7 reverse video.
    let mono_surface = MemoryTuiSurface::builder(32, 8)
        .color(TuiColor::Monochrome)
        .build();
    let mut light_app = App::builder(mono_surface).theme(Theme::light()).build();
    let light_root = light_app.spawn_root().id();
    light_app.compose(light_root, |cx| {
        ui! {
            Column (gap: 1) {
                Text ("LightPlain")
                View (bg_color: ColorToken::Primary, width: 10, height: 1) {
                    Text ("Action", text_color: ColorToken::OnPrimary)
                }
            }
        }
    });
    light_app.render().unwrap();
    let light_ansi = String::from_utf8_lossy(light_app.backend.ansi_output());
    assert!(
        !light_ansi.contains("38;") && !light_ansi.contains("48;"),
        "Monochrome light theme must emit zero colour SGR codes: {light_ansi:?}"
    );
    assert!(
        light_ansi.contains("\x1b[39;49mL") && light_ansi.contains("LightPlain"),
        "Light theme Surface text must NOT be reversed under Monochrome: {light_ansi:?}"
    );
    assert!(
        light_ansi.contains("\x1b[7mA") && light_ansi.contains("Action"),
        "Contrasting Primary fill on Light theme must emit SGR 7 reverse under Monochrome: {light_ansi:?}"
    );
}

#[test]
fn tui_memory_surface_set_color_switches_quantization_at_runtime() {
    let surface = MemoryTuiSurface::builder(24, 4)
        .color(TuiColor::TrueColor)
        .build();
    let mut app = App::builder(surface).theme(Theme::dark()).build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (bg_color: ColorToken::Primary, width: 12, height: 1) {
                Text ("Accent", text_color: ColorToken::OnPrimary)
            }
        }
    });
    app.render().unwrap();
    let truecolor = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(
        truecolor.contains("48;2;"),
        "TrueColor must emit 24-bit RGB SGR: {truecolor:?}"
    );

    app.backend.set_color(TuiColor::Ansi256);
    app.render().unwrap();
    let ansi256 = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(
        ansi256.contains("48;5;") && !ansi256.contains("48;2;"),
        "Ansi256 runtime switch must emit 256-colour SGR without 24-bit RGB: {ansi256:?}"
    );

    app.backend.set_color(TuiColor::Monochrome);
    app.render().unwrap();
    let mono = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(
        !mono.contains("38;") && !mono.contains("48;"),
        "Monochrome runtime switch must omit colour SGR escapes: {mono:?}"
    );
}
