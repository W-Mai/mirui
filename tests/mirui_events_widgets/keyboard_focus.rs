use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mirui::app::App;
use mirui::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use mirui::core::cache::MaxSize;
use mirui::input::event::focus::{FocusState, Focusable};
use mirui::input::event::gesture::Tap;
use mirui::input::event::input::{
    InputEvent, KEY_ESCAPE, KEY_RETURN, KEY_TAB, KeyModifiers, PhysicalKey,
};
use mirui::input::event::scroll::components::{ScrollAxis, ScrollConfig, ScrollOffset};
use mirui::render::font::{
    Font, FontFaceId, FontManager, FontMetrics, FontProvider, GlyphId, RasterGlyph,
};
use mirui::render::{DrawCommand, DrawRequest, RenderError, RenderRoute, Renderer};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Dimension, Fixed, Rect, Viewport};
use mirui::ui;
use mirui::ui::theme::{ColorToken, Theme};
use mirui::ui::widgets::{ButtonSize, Checkbox, Slider, Switch, TabBar, TabKey, TextEditing};
use mirui::ui::{ComputedRect, Style, render_system};

struct CellFontProvider;

impl FontProvider for CellFontProvider {
    fn face_id(&self) -> FontFaceId {
        FontFaceId::new(901)
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        u16::try_from(ch as u32).ok().map(GlyphId::new)
    }

    fn glyph_advance(&self, _glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
        Some(Fixed::ONE)
    }

    fn raster(
        &self,
        _glyph: GlyphId,
        _layout_ppem: u16,
        _output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        None
    }

    fn metrics(&self, _ppem: u16) -> FontMetrics {
        FontMetrics {
            ascender: Fixed::ONE,
            descender: Fixed::ZERO,
            line_height: Fixed::ONE,
        }
    }

    fn glyph_ink_bounds(&self, _glyph: GlyphId, _ppem: u16) -> Option<Rect> {
        Some(Rect::new(0, 0, 1, 1))
    }
}

fn cell_fonts() -> FontManager {
    let font = Font::from_provider("Cell", 1, Rc::new(CellFontProvider));
    FontManager::new(MaxSize::Count(4), font)
}

type HeadlessApp = App<FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;

fn noop_flush(_: &[u8], _: mirui::types::PhysicalRect) {}

fn headless_surface(w: u16, h: u16) -> FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)> {
    FramebufSurface::new(w, h, noop_flush)
}

fn send_key(
    app: &mut HeadlessApp,
    code: u32,
    physical: Option<PhysicalKey>,
    pressed: bool,
    modifiers: KeyModifiers,
) {
    app.send_input(InputEvent::Key {
        physical,
        code,
        pressed,
        modifiers: Some(modifiers),
        repeat: Some(false),
    });
    let _ = app.render();
}

struct RecordingRenderer {
    borders: Vec<(Rect, Color)>,
    fills: Vec<(Rect, Color)>,
}

impl RecordingRenderer {
    fn new() -> Self {
        Self {
            borders: Vec::new(),
            fills: Vec::new(),
        }
    }
}

impl Renderer for RecordingRenderer {
    type TargetState = ();

    fn route(&self, _: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        Ok(RenderRoute::Native)
    }

    fn submit(&mut self, draw: &mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let req = draw.request();
        match req.command {
            DrawCommand::Border { area, color, .. } => self.borders.push((*area, *color)),
            DrawCommand::Fill { area, color, .. } => self.fills.push((*area, *color)),
            _ => {}
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
}

#[test]
fn keyboard_focus_plugin_tab_arrows_escape_and_tab_key_insert_precedence() {
    let mut app = App::builder(headless_surface(320, 200))
        .plugin(
            KeyboardFocusPlugin::new()
                .with_arrows(ArrowFocus::Fallback)
                .with_escape_blur(true),
        )
        .build();
    let root = app.spawn_root().id();

    app.compose(root, |cx| {
        ui! {
            Column (gap: 8, padding: 8) {
                Button (id: "b1", text: "First") [
                    Focusable,
                ]
                TextInput (id: "editor")
                Button (id: "b2", text: "Second") [
                    Focusable,
                ]
            }
        }
    });
    let b1 = app.world.find_by_id("b1").unwrap();
    let editor = app.world.find_by_id("editor").unwrap();
    let _b2 = app.world.find_by_id("b2").unwrap();
    let editor_mut = app.world.get_mut::<TextEditing>(editor).unwrap();
    editor_mut.set_text("hi").unwrap();
    editor_mut.set_tab_key(TabKey::Insert);
    app.render().unwrap();

    // Tab cycles through b1 -> editor -> b2.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(b1)
    );

    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );

    // Inside TextInput with TabKey::Insert, plain Tab MUST be consumed by TextEditing
    // (inserting '\t') BEFORE KeyboardFocusPlugin sees it!
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(editor),
        "TabKey::Insert must keep focus on the editor"
    );
    let text = app
        .world
        .get::<TextEditing>(editor)
        .unwrap()
        .read(|s| String::from(s));
    assert!(text.contains('\t'), "expected inserted tab, got {text:?}");

    // Shift+Tab escapes TextInput even when TabKey::Insert is active, moving focus back to b1.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(b1)
    );

    // ArrowDown falls through unconsumed from b1 to spatial focus move -> editor.
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );

    // Escape blurs when with_escape_blur(true).
    send_key(
        &mut app,
        KEY_ESCAPE,
        Some(PhysicalKey::Escape),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(app.world.resource::<FocusState>().unwrap().focused, None);
}

#[test]
fn keyboard_focus_plugin_arrow_modes_alt_only_and_off() {
    // AltOnly ignores plain arrows but moves focus on Alt+Arrow.
    let mut app = App::builder(headless_surface(200, 120))
        .plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::AltOnly))
        .build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (gap: 8, padding: 8) {
                Button (id: "top", text: "Top") [
                    Focusable,
                ]
                Button (id: "bottom", text: "Bottom") [
                    Focusable,
                ]
            }
        }
    });
    let top = app.world.find_by_id("top").unwrap();
    let bottom = app.world.find_by_id("bottom").unwrap();
    app.render().unwrap();

    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(top)
    );

    send_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(top),
        "AltOnly must ignore plain ArrowDown"
    );

    send_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        true,
        KeyModifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(bottom)
    );

    // Off ignores both plain and Alt+Arrow.
    let mut app_off = App::builder(headless_surface(200, 120))
        .plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Off))
        .build();
    let root_off = app_off.spawn_root().id();
    app_off.compose(root_off, |cx| {
        ui! {
            Column (gap: 8, padding: 8) {
                Button (id: "a", text: "A") [
                    Focusable,
                ]
                Button (id: "b", text: "B") [
                    Focusable,
                ]
            }
        }
    });
    let a = app_off.world.find_by_id("a").unwrap();
    app_off.render().unwrap();
    send_key(
        &mut app_off,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    send_key(
        &mut app_off,
        0,
        Some(PhysicalKey::ArrowDown),
        true,
        KeyModifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        app_off.world.resource::<FocusState>().unwrap().focused,
        Some(a)
    );
}

#[test]
fn built_in_widgets_activate_on_keyboard_when_focused_and_consume_arrows() {
    let taps = Arc::new(AtomicUsize::new(0));
    let taps_cb = taps.clone();

    let mut app = App::builder(headless_surface(320, 240))
        .plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback))
        .build();
    let root = app.spawn_root().id();

    app.compose(root, |cx| {
        ui! {
            Column (gap: 4, padding: 4) {
                Button (id: "btn", text: "Act") [
                    Focusable,
                ] on Tap(move |_: &Tap| {
                    taps_cb.fetch_add(1, Ordering::Relaxed);
                })
                Button (id: "plain_btn", text: "NotFocusable")
                Checkbox (id: "cb", frame: (20, 20)) [
                    Focusable,
                ]
                Switch (id: "sw", frame: (40, 20)) [
                    Focusable,
                ]
                Slider (
                    id: "sl",
                    frame: (120, 20),
                    min: Fixed::ZERO,
                    max: Fixed::from_int(100),
                    value: Fixed::from_int(50)
                ) [
                    Focusable,
                ]
                TabBar (id: "tb", frame: (120, 24), count: 3) [
                    Focusable,
                ]
                Column (id: "scroller", frame: (120, 40)) [
                    Focusable,
                    ScrollOffset::default(),
                    ScrollConfig {
                        direction: ScrollAxis::Vertical,
                        content_height: Fixed::from_int(400),
                        ..Default::default()
                    },
                ]
            }
        }
    });
    let btn = app.world.find_by_id("btn").unwrap();
    let plain_btn = app.world.find_by_id("plain_btn").unwrap();
    let cb = app.world.find_by_id("cb").unwrap();
    let sw = app.world.find_by_id("sw").unwrap();
    let sl = app.world.find_by_id("sl").unwrap();
    let tb = app.world.find_by_id("tb").unwrap();
    let scroller = app.world.find_by_id("scroller").unwrap();
    app.render().unwrap();

    // Explicit Focusable hygiene: Button without [Focusable] must NOT be Focusable.
    assert!(app.world.get::<Focusable>(plain_btn).is_none());

    // Pressing Return while nothing is focused does NOT trigger Button tap.
    send_key(
        &mut app,
        KEY_RETURN,
        Some(PhysicalKey::Enter),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(taps.load(Ordering::Relaxed), 0);

    // Focus Button -> Enter and Space each trigger Tap.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(btn)
    );
    send_key(
        &mut app,
        KEY_RETURN,
        Some(PhysicalKey::Enter),
        true,
        KeyModifiers::default(),
    );
    send_key(
        &mut app,
        KEY_RETURN,
        Some(PhysicalKey::Enter),
        false,
        KeyModifiers::default(),
    );
    assert_eq!(taps.load(Ordering::Relaxed), 1);
    send_key(
        &mut app,
        u32::from(b' '),
        Some(PhysicalKey::Space),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(taps.load(Ordering::Relaxed), 2);

    // Tab -> Checkbox (skips plain_btn!) -> Space toggles.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(cb)
    );
    assert!(!app.world.get::<Checkbox>(cb).unwrap().checked);
    send_key(
        &mut app,
        u32::from(b' '),
        Some(PhysicalKey::Space),
        true,
        KeyModifiers::default(),
    );
    assert!(app.world.get::<Checkbox>(cb).unwrap().checked);

    // Tab -> Switch -> Enter toggles.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(sw)
    );
    assert!(!app.world.get::<Switch>(sw).unwrap().on);
    send_key(
        &mut app,
        KEY_RETURN,
        Some(PhysicalKey::Enter),
        true,
        KeyModifiers::default(),
    );
    assert!(app.world.get::<Switch>(sw).unwrap().on);

    // Tab -> Slider -> Right increases value and consumes the arrow (stays focused!).
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(sl)
    );
    let before = app.world.get::<Slider>(sl).unwrap().value;
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowRight),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(sl)
    );
    assert!(app.world.get::<Slider>(sl).unwrap().value > before);
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::Home),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(app.world.get::<Slider>(sl).unwrap().value, Fixed::ZERO);
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::End),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.get::<Slider>(sl).unwrap().value,
        Fixed::from_int(100)
    );

    // Tab -> TabBar -> Right moves selection and consumes arrow.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(tb)
    );
    assert_eq!(app.world.get::<TabBar>(tb).unwrap().selected, 0);
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowRight),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(app.world.get::<TabBar>(tb).unwrap().selected, 1);
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(tb)
    );
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::End),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(app.world.get::<TabBar>(tb).unwrap().selected, 2);

    // Tab -> Scroll -> ArrowDown scrolls y > 0.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(scroller)
    );
    assert_eq!(
        app.world.get::<ScrollOffset>(scroller).unwrap().y,
        Fixed::ZERO
    );
    send_key(
        &mut app,
        0,
        Some(PhysicalKey::ArrowDown),
        true,
        KeyModifiers::default(),
    );
    assert!(app.world.get::<ScrollOffset>(scroller).unwrap().y > Fixed::ZERO);
}

#[test]
fn color_token_focus_renders_border_and_constrained_palettes_have_contrast() {
    for theme in [
        Theme::dark(),
        Theme::light(),
        Theme::monochrome(),
        Theme::ansi16(),
    ] {
        assert_ne!(
            theme.resolve(ColorToken::Surface),
            theme.resolve(ColorToken::OnSurface)
        );
        assert_ne!(
            theme.resolve(ColorToken::Surface),
            theme.resolve(ColorToken::Focus)
        );
    }

    let mut app = App::builder(headless_surface(160, 80))
        .theme(Theme::ansi16())
        .plugin(KeyboardFocusPlugin::new())
        .build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Button (id: "focus_btn", text: "FocusMe") [
                Focusable,
            ]
        }
    });
    let btn = app.world.find_by_id("focus_btn").unwrap();
    app.render().unwrap();

    let focus_color = app.theme().resolve(ColorToken::Focus);
    let viewport = Viewport::new(160, 80, Fixed::ONE);

    // Unfocused: no Focus border.
    let mut rec_before = RecordingRenderer::new();
    render_system::render(&app.world, root, &viewport, &mut rec_before).unwrap();
    assert!(
        !rec_before.borders.iter().any(|(_, c)| *c == focus_color),
        "unfocused button should not draw Focus border"
    );

    // Focus via Tab -> draws ColorToken::Focus border.
    send_key(
        &mut app,
        KEY_TAB,
        Some(PhysicalKey::Tab),
        true,
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(btn)
    );

    let mut rec_after = RecordingRenderer::new();
    render_system::render(&app.world, root, &viewport, &mut rec_after).unwrap();
    assert!(
        rec_after.borders.iter().any(|(_, c)| *c == focus_color),
        "focused Focusable button must draw ColorToken::Focus border"
    );
}

#[test]
fn widget_metrics_preserve_gui_defaults_and_scale_cleanly_at_1x1_cell_native() {
    // 1) GUI default font (line_height >= 8) keeps exact pixel metrics.
    let mut gui_app = App::headless(200, 120);
    let gui_root = gui_app.spawn_root().id();
    gui_app.compose(gui_root, |cx| {
        ui! {
            Column (gap: 4) {
                Button (id: "reg", text: "OK")
                Button (id: "cmp", text: "OK", size: ButtonSize::Compact)
                TextInput (id: "inp")
            }
        }
    });
    gui_app.render().unwrap();
    let gui_btn_reg = gui_app.world.find_by_id("reg").unwrap();
    let gui_btn_cmp = gui_app.world.find_by_id("cmp").unwrap();
    let gui_input = gui_app.world.find_by_id("inp").unwrap();

    let reg_style = gui_app.world.get::<Style>(gui_btn_reg).unwrap();
    assert_eq!(reg_style.layout.min_height, Dimension::px(28));
    assert_eq!(reg_style.layout.padding.top, Dimension::px(4));
    assert_eq!(reg_style.layout.padding.left, Dimension::px(8));

    let cmp_style = gui_app.world.get::<Style>(gui_btn_cmp).unwrap();
    assert_eq!(cmp_style.layout.min_height, Dimension::px(20));
    assert_eq!(cmp_style.layout.padding.top, Dimension::px(2));
    assert_eq!(cmp_style.layout.padding.left, Dimension::px(4));

    let gui_input_rect = gui_app.world.get::<ComputedRect>(gui_input).unwrap().0;
    assert!(gui_input_rect.h >= Fixed::from_int(14));

    // 2) 1x1 cell-native font (line_height == 1): Button, TextInput, Switch, TabBar
    // all lay out cleanly in 1-row terminal height without collapsing!
    let mut tui_app = App::builder(headless_surface(40, 12))
        .fonts(cell_fonts())
        .build();
    let tui_root = tui_app.spawn_root().id();
    tui_app.compose(tui_root, |cx| {
        ui! {
            Column () {
                Button (id: "t_btn", text: "OK")
                TextInput (id: "t_inp", border_width: Fixed::ZERO)
                Switch (id: "t_sw", on: true, frame: (4, 1))
                TabBar (id: "t_tb", count: 2, frame: (10, 1))
            }
        }
    });
    tui_app.render().unwrap();

    let tui_btn = tui_app.world.find_by_id("t_btn").unwrap();
    let tui_input = tui_app.world.find_by_id("t_inp").unwrap();
    let tui_sw = tui_app.world.find_by_id("t_sw").unwrap();
    let tui_tb = tui_app.world.find_by_id("t_tb").unwrap();

    let tui_btn_rect = tui_app.world.get::<ComputedRect>(tui_btn).unwrap().0;
    assert_eq!(
        tui_btn_rect.h,
        Fixed::ONE,
        "1x1 cell-native Button must be 1 row tall, not 28 rows"
    );

    let tui_input_rect = tui_app.world.get::<ComputedRect>(tui_input).unwrap().0;
    assert_eq!(
        tui_input_rect.h,
        Fixed::ONE,
        "1x1 cell-native borderless TextInput must be 1 row tall"
    );

    // Render Switch & TabBar in 1-row cells and verify thumb + indicator stay visible (h == 1).
    let mut rec = RecordingRenderer::new();
    let viewport = Viewport::new(40, 12, Fixed::ONE);
    render_system::render(&tui_app.world, tui_root, &viewport, &mut rec).unwrap();
    let sw_rect = tui_app.world.get::<ComputedRect>(tui_sw).unwrap().0;
    let tb_rect = tui_app.world.get::<ComputedRect>(tui_tb).unwrap().0;
    assert!(
        rec.fills
            .iter()
            .any(|(r, _)| r.y == sw_rect.y && r.h == Fixed::ONE && r.w == Fixed::ONE),
        "1-row Switch must render a visible 1x1 thumb"
    );
    assert!(
        rec.fills
            .iter()
            .any(|(r, _)| r.y == tb_rect.y && r.h == Fixed::ONE),
        "1-row TabBar must clamp indicator height to 1"
    );
}
