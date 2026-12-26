use mirui::core::model::SharedValue;
#[cfg(feature = "tui")]
use mirui::input::event::input::KEY_ESCAPE;
use mirui::input::event::input::{InputEvent, KeyModifiers, PhysicalKey};
use mirui::prelude::*;
#[cfg(feature = "tui")]
use mirui::render::backends::tui::image_proto::{encode_kitty_rgba, encode_sixel_rgba};
#[cfg(feature = "tui")]
use mirui::render::texture::{ColorFormat, Texture};
#[cfg(feature = "tui")]
use mirui::surface::{MemoryTuiSurface, TuiGraphics, TuiSurfaceBuilder};
use mirui::ui::ComputedRect;
#[cfg(feature = "tui")]
use mirui::ui::widgets::ImageSource;

#[cfg(feature = "tui")]
fn press_key<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    code: u32,
    physical: Option<PhysicalKey>,
    modifiers: KeyModifiers,
) {
    app.send_input(InputEvent::Key {
        code,
        physical,
        pressed: true,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
    app.send_input(InputEvent::Key {
        code,
        physical,
        pressed: false,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
}

#[cfg(feature = "tui")]
#[model]
struct ActionLog {
    #[observe]
    count: u32,
    #[observe]
    last: String,
}

#[cfg(feature = "tui")]
#[model]
impl ActionLog {
    fn record(&mut self, action: &str) {
        self.count += 1;
        self.last = String::from(action);
    }
}

#[cfg(feature = "tui")]
#[event]
fn on_keymap(log: model!(ActionLog), event: event!(KeymapTriggered)) {
    log.record(event.action);
}

#[cfg(feature = "tui")]
#[test]
fn keymap_chords_timeout_escape_scope_and_help_bar_rendering() {
    let mut app = App::new(MemoryTuiSurface::new(48, 4));
    app.world.insert_resource(MonoClock::manual(100_000_000)); // 100ms
    let log = app
        .add_model(ActionLog {
            count: 0,
            last: String::new(),
        })
        .finish();

    app.add_plugin(
        KeymapPlugin::new()
            .with_timeout_ms(500)
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyG),
                ),
                "scroll.top",
                "Top",
            ))
            .bind(KeyBinding::global(
                KeyChord::triple(
                    KeyStroke::key(PhysicalKey::Space),
                    KeyStroke::key(PhysicalKey::KeyF),
                    KeyStroke::key(PhysicalKey::KeyF),
                ),
                "picker.files",
                "Files",
            ))
            .bind(KeyBinding::scoped(
                "editor",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyS)),
                "file.save",
                "Save",
            )),
    );
    app.on_event(KeymapTriggered::EVENT, on_keymap::callback(log.share()));

    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (width: 48, height: 4) {
                HelpBar (id: "help")
            }
        }
    });
    app.render().unwrap();

    // HelpBar shows global bindings ("g g Top  Space f f Files"), hiding "editor"-scoped Save!
    let row0 = app.backend.row_text(0);
    assert!(
        row0.contains("g g Top") && row0.contains("Space f f Files"),
        "HelpBar must show active global bindings, got: {row0:?}"
    );
    assert!(
        !row0.contains("Save"),
        "Scoped binding must stay hidden outside its scope, got: {row0:?}"
    );

    // Press 'g' -> buffered prefix; HelpBar narrows to "g g Top" (which-key style!).
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyG),
        KeyModifiers::default(),
    );
    assert_eq!(log.count(), 0);
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().pending().len(),
        1
    );
    // Second 'g' within 500ms completes chord "scroll.top"!
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(100);
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyG),
        KeyModifiers::default(),
    );
    assert_eq!(log.count(), 1);
    assert_eq!(log.last(), "scroll.top");

    // 3-key chord: Space -> f -> Escape cancels without firing!
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::Space),
        KeyModifiers::default(),
    );
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyF),
        KeyModifiers::default(),
    );
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().pending().len(),
        2
    );
    press_key(
        &mut app,
        KEY_ESCAPE,
        Some(PhysicalKey::Escape),
        KeyModifiers::default(),
    );
    assert!(
        app.world
            .resource::<KeymapState>()
            .unwrap()
            .pending()
            .is_empty()
    );
    assert_eq!(log.count(), 1);

    // 3-key chord: Space -> f -> f completes "picker.files"!
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::Space),
        KeyModifiers::default(),
    );
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyF),
        KeyModifiers::default(),
    );
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyF),
        KeyModifiers::default(),
    );
    assert_eq!(log.count(), 2);
    assert_eq!(log.last(), "picker.files");

    // Timeout expiration: press 'g', advance 800ms (> 500ms), press 'g' -> does NOT complete on 2nd 'g'!
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyG),
        KeyModifiers::default(),
    );
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(800);
    press_key(
        &mut app,
        0,
        Some(PhysicalKey::KeyG),
        KeyModifiers::default(),
    );
    assert_eq!(log.count(), 2);
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().pending().len(),
        1
    );

    // Activate "editor" scope -> Ctrl+S triggers "file.save"!
    app.world
        .resource_mut::<KeymapState>()
        .unwrap()
        .set_scope("editor");
    let ctrl = KeyModifiers {
        control: true,
        ..Default::default()
    };
    press_key(&mut app, 0, Some(PhysicalKey::KeyS), ctrl);
    assert_eq!(log.count(), 3);
    assert_eq!(log.last(), "file.save");
}

#[test]
fn dimension_em_scales_automatically_between_tui_native_and_gui_font_size() {
    // Same declarative layout with Dimension::Em: width = 4.em(), height = 2.em(), padding = 1.em()!
    assert_eq!(core::mem::size_of::<Dimension>(), 8);

    // 1. TUI Native (line_height = 1 cell): 4em = 4, 2em = 2, 1em gap = 1!
    #[cfg(feature = "tui")]
    {
        let mut tui_app = App::new(MemoryTuiSurface::new(30, 10));
        let tui_root = tui_app.spawn_root().id();
        tui_app.compose(tui_root, |cx| {
            ui! {
                Row (gap: 1.em()) {
                    View (id: "lead", width: 1.em(), height: 1.em())
                    View (id: "box", width: 4.em(), height: 2.em())
                }
            }
        });
        tui_app.render().unwrap();
        let tui_rect = tui_app
            .world
            .get::<ComputedRect>(tui_app.world.find_by_id("box").unwrap())
            .unwrap()
            .0;
        assert_eq!(tui_rect.x, Fixed::from_int(2));
        assert_eq!(tui_rect.y, Fixed::ZERO);
        assert_eq!(tui_rect.w, Fixed::from_int(4));
        assert_eq!(tui_rect.h, Fixed::from_int(2));
    }

    // 2. GUI Headless (8px bitmap font, line_height = 8px): 1em lead + 1em gap = 16px, 4em = 32px, 2em = 16px!
    let mut gui_app = App::headless(200, 100);
    let gui_root = gui_app.spawn_root().id();
    gui_app.compose(gui_root, |cx| {
        ui! {
            Row (gap: 1.em()) {
                View (id: "lead", width: 1.em(), height: 1.em())
                View (id: "box", width: 4.em(), height: 2.em())
            }
        }
    });
    gui_app.render().unwrap();
    let gui_lead = gui_app
        .world
        .get::<ComputedRect>(gui_app.world.find_by_id("lead").unwrap())
        .unwrap()
        .0;
    let gui_rect = gui_app
        .world
        .get::<ComputedRect>(gui_app.world.find_by_id("box").unwrap())
        .unwrap()
        .0;
    assert!(gui_lead.w >= Fixed::from_int(8));
    assert_eq!(gui_rect.x, gui_lead.w * Fixed::from_int(2));
    assert_eq!(gui_rect.w, gui_lead.w * Fixed::from_int(4));
    assert_eq!(gui_rect.h, gui_lead.w * Fixed::from_int(2));
}

#[cfg(feature = "tui")]
#[test]
fn memory_tui_inline_resize_and_insert_before_stream_scrollback() {
    let mut app = App::new(MemoryTuiSurface::new(40, 4));
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: Fixed::ONE) {
                Text ("Live Inline Prompt")
            }
        }
    });
    app.render().unwrap();
    assert_eq!(app.backend.grid().rows(), 4);

    // Flush completed lines above inline viewport.
    app.backend
        .insert_before(&["Assistant: Done!", "  +3 files updated"]);
    assert_eq!(
        app.backend.scrollback(),
        &["Assistant: Done!", "  +3 files updated"]
    );

    // Dynamically grow inline viewport from 4 -> 8 rows (e.g. prompt auto-grew!).
    app.backend.resize_inline(8);
    app.render().unwrap();
    assert_eq!(app.backend.grid().rows(), 8);
    assert!(app.backend.row_text(0).contains("Live Inline Prompt"));
}

#[cfg(feature = "tui")]
#[test]
fn tui_kitty_and_sixel_image_protocols_emit_valid_escape_sequences() {
    // 2x2 solid red/blue RGBA pixels.
    let rgba: [u8; 16] = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
    ];

    // Direct encoder sanity checks.
    let mut kitty_out = Vec::new();
    encode_kitty_rgba(&mut kitty_out, 2, 1, 4, 2, 2, 2, &rgba);
    let kitty_str = String::from_utf8(kitty_out).unwrap();
    assert!(kitty_str.starts_with("\x1b[2;3H\x1b_Ga=T,f=32,s=2,v=2,c=4,r=2,C=1,q=2,z=-1,m=0;"));
    assert!(kitty_str.ends_with("\x1b\\"));

    let mut sixel_out = Vec::new();
    encode_sixel_rgba(&mut sixel_out, 1, 0, 2, 2, &rgba);
    let sixel_str = String::from_utf8(sixel_out).unwrap();
    assert!(sixel_str.starts_with("\x1b[1;2H\x1bP0;1;0q\"1;1;2;2"));
    assert!(sixel_str.ends_with("\x1b\\"));

    // End-to-end Image widget rendering through MemoryTuiSurface with TuiGraphics::Kitty!
    const STATIC_RGBA: [u8; 16] = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
    ];
    let surface = MemoryTuiSurface::builder(20, 6)
        .graphics(TuiGraphics::Kitty)
        .build();
    let mut app = App::new(surface);
    let tex = Texture::from_static(&STATIC_RGBA, 2, 2, ColorFormat::RGBA8888).unwrap();
    let src = ImageSource::from(tex);
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Image (width: 4, height: 2, src: src.clone())
        }
    });
    app.render().unwrap();
    let ansi = String::from_utf8_lossy(app.backend.last_ansi_frame());
    assert!(
        ansi.contains("\x1b_Ga=T,f=32,s=2,v=2,c=4,r=2"),
        "TuiGraphics::Kitty must emit Kitty APC payload in ANSI frame, got: {ansi:?}"
    );

    // End-to-end Image widget rendering through MemoryTuiSurface with TuiGraphics::Sixel!
    let sixel_surface = MemoryTuiSurface::builder(20, 6)
        .graphics(TuiGraphics::Sixel)
        .build();
    let mut sixel_app = App::new(sixel_surface);
    let src2 =
        ImageSource::from(Texture::from_static(&STATIC_RGBA, 2, 2, ColorFormat::RGBA8888).unwrap());
    let root2 = sixel_app.spawn_root().id();
    sixel_app.compose(root2, move |cx| {
        ui! {
            Image (width: 4, height: 2, src: src2.clone())
        }
    });
    sixel_app.render().unwrap();
    let sixel_ansi = String::from_utf8_lossy(sixel_app.backend.last_ansi_frame());
    assert!(
        sixel_ansi.contains("\x1bP0;1;0q\"1;1;2;2"),
        "TuiGraphics::Sixel must emit Sixel DCS payload in ANSI frame, got: {sixel_ansi:?}"
    );
}

#[test]
fn help_bar_renders_key_and_label_glyphs_in_gui() {
    use mirui::surface::FramebufferAccess;

    let mut app = App::headless(200, 24);
    let bg = Color::rgb(12, 14, 18);
    app.add_plugin(KeymapPlugin::new().bind(KeyBinding::global(
        KeyChord::pair(
            KeyStroke::key(PhysicalKey::KeyG),
            KeyStroke::key(PhysicalKey::KeyG),
        ),
        "scroll.top",
        "Top",
    )));
    const STATIC_HINTS: [HelpHint; 1] = [HelpHint::new("Esc", "Close")];
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Row (width: 200, height: 24, bg_color: bg) {
                HelpBar (id: "gui_help", hints: &STATIC_HINTS[..])
            }
        }
    });
    app.render().unwrap();

    let fb = app.backend.framebuffer();
    let px = fb.read_pixels().unwrap();
    let non_bg = px
        .bytes()
        .chunks_exact(4)
        .filter(|c| c[0] != bg.r || c[1] != bg.g || c[2] != bg.b)
        .count();
    assert!(
        non_bg > 20,
        "GUI HelpBar must paint key & label glyph pixels, got {non_bg}"
    );
}

#[model]
struct FontScaleModel {
    #[observe]
    size: u16,
}

#[model]
impl FontScaleModel {
    fn set_size(&mut self, size: u16) {
        self.size = size;
    }
}

#[test]
fn dimension_em_invalidates_and_relayouts_on_font_size_change() {
    let mut app = App::headless(240, 120);
    let model = app.add_model(FontScaleModel { size: 8 }).finish();
    let m = model.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Row (font_size: ${ m.size() }) {
                View (id: "em_box", width: 2.em(), height: 1.em())
            }
        }
    });
    app.render().unwrap();
    let box_e = app.world.find_by_id("em_box").unwrap();
    let r1 = app.world.get::<ComputedRect>(box_e).unwrap().0;

    model.set_size(16);
    app.render().unwrap();
    let r2 = app.world.get::<ComputedRect>(box_e).unwrap().0;
    assert!(
        r2.w > r1.w && r2.h > r1.h,
        "Changing ancestor font_size must invalidate & relayout Dimension::Em: r1={r1:?}, r2={r2:?}"
    );
}

#[cfg(feature = "tui")]
#[test]
fn tui_kitty_and_sixel_render_vector_canvas_via_inline_protocol() {
    use mirui::ui::widgets::{Canvas, CanvasFit};

    for mode in [TuiGraphics::Kitty, TuiGraphics::Sixel] {
        let surface = MemoryTuiSurface::builder(20, 6).graphics(mode).build();
        let mut app = App::new(surface);
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            ui! {
                Canvas (
                    id: "vec_canvas",
                    frame: (12, 4),
                    view_box: (100, 100),
                    fit: CanvasFit::Contain
                )
            }
        });
        let canvas_e = app.world.find_by_id("vec_canvas").unwrap();
        app.world
            .get_mut::<Canvas>(canvas_e)
            .unwrap()
            .fill_circle(50, 50, 40, ColorToken::Primary);
        app.render().unwrap();

        let ansi = String::from_utf8_lossy(app.backend.last_ansi_frame());
        match mode {
            TuiGraphics::Kitty => assert!(
                ansi.contains("\x1b_Ga=T,f=32,"),
                "Vector Canvas under Kitty must emit Kitty inline image, got: {ansi:?}"
            ),
            TuiGraphics::Sixel => assert!(
                ansi.contains("\x1bP0;1;0q"),
                "Vector Canvas under Sixel must emit Sixel inline image, got: {ansi:?}"
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn keymap_prefix_shadowed_exact_timeout_mismatch_and_normalized_matching() {
    use mirui::input::event::input::Key;
    use mirui::input::event::keymap::KeymapState;

    // 1. KeyStroke normalization: physical-only binding matches char-only key & vice versa.
    let phys_g = KeyStroke::key(PhysicalKey::KeyG);
    let char_g = KeyStroke::char('g');
    let char_only_event = Key {
        code: b'g' as u32,
        physical: None,
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    };
    let phys_only_event = Key {
        code: 0,
        physical: Some(PhysicalKey::KeyG),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    };
    assert!(phys_g.matches(&char_only_event));
    assert!(char_g.matches(&phys_only_event));

    // 2. Prefix-shadowed exact binding (`g` + `g g` + `q`):
    let mut km = KeymapState::new();
    km.set_timeout_ms(300);
    km.add_binding(KeyBinding::global(
        KeyChord::single(KeyStroke::key(PhysicalKey::KeyG)),
        "act.g",
        "G",
    ));
    km.add_binding(KeyBinding::global(
        KeyChord::pair(
            KeyStroke::key(PhysicalKey::KeyG),
            KeyStroke::key(PhysicalKey::KeyG),
        ),
        "act.gg",
        "Top",
    ));
    km.add_binding(KeyBinding::global(
        KeyChord::single(KeyStroke::key(PhysicalKey::KeyQ)),
        "act.quit",
        "Quit",
    ));

    // Press `g` -> deferred pending exact (must wait for second `g` or timeout).
    let (consumed, evs) = km.process_key_all(&phys_only_event, 100);
    assert!(consumed);
    assert_eq!(evs, [None, None]);
    assert_eq!(km.pending().len(), 1);

    // Timeout expiry via `expire_pending` (driven by PreRender system) commits `act.g`!
    let expired = km
        .expire_pending(450)
        .expect("must fire deferred exact `g`");
    assert_eq!(expired.action, "act.g");
    assert!(km.pending().is_empty());

    // Press `g` then non-matching `q` -> commits deferred `act.g` AND re-evaluates `q` -> `act.quit`!
    let _ = km.process_key_all(&phys_only_event, 500);
    let key_q = Key {
        code: b'q' as u32,
        physical: Some(PhysicalKey::KeyQ),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    };
    let (consumed_q, evs_q) = km.process_key_all(&key_q, 550);
    assert!(consumed_q);
    assert_eq!(evs_q[0].map(|e| e.action), Some("act.g"));
    assert_eq!(evs_q[1].map(|e| e.action), Some("act.quit"));
}

#[test]
fn dimension_em_animatable_and_icon_table_resolution() {
    use mirui::anim::Animatable;

    // 1. Animatable lerp for Dimension::Em.
    let mid = Dimension::lerp(
        Dimension::Em(Fixed::ONE),
        Dimension::Em(Fixed::from_int(3)),
        Fixed::HALF,
    );
    assert_eq!(mid, Dimension::Em(Fixed::from_int(2)));

    // 2. PreRender KeymapPlugin auto-expiry also works inside a real App without extra key input.
    let mut app = App::headless(120, 60);
    app.world.insert_resource(MonoClock::manual(100_000_000));
    app.add_plugin(
        KeymapPlugin::new()
            .with_timeout_ms(200)
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyG),
                ),
                "top",
                "Top",
            )),
    );
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            HelpBar (width: 100, height: 20)
        }
    });
    app.render().unwrap();
    app.send_input(InputEvent::Key {
        code: b'g' as u32,
        physical: Some(PhysicalKey::KeyG),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    });
    assert_eq!(
        app.world
            .resource::<mirui::input::event::keymap::KeymapState>()
            .unwrap()
            .pending()
            .len(),
        1
    );
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(300);
    app.tick();
    assert!(
        app.world
            .resource::<mirui::input::event::keymap::KeymapState>()
            .unwrap()
            .pending()
            .is_empty(),
        "PreRender keymap_tick_expiry must clear expired chord without needing another key"
    );
}

#[cfg(feature = "tui")]
#[test]
fn tui_kitty_inline_row_origin_delete_and_frame_end_cursor_sync() {
    use mirui::input::event::focus::focus_entity;
    use mirui::surface::Surface;
    use mirui::ui::text_input::TextInputCaret;
    use mirui::ui::widgets::{TextDocument, TextEditing};

    #[model]
    struct ToggleImg {
        #[observe]
        show: bool,
    }
    #[model]
    impl ToggleImg {
        fn hide(&mut self) {
            self.show = false;
        }
    }

    let tex = Texture::from_vec(vec![255u8; 4 * 2 * 4], 4, 2, ColorFormat::RGBA8888).unwrap();
    let img = ImageSource::from(tex);

    let surface = MemoryTuiSurface::builder(24, 6)
        .graphics(TuiGraphics::Kitty)
        .build();
    let mut app = App::new(surface);
    let st = app.add_model(ToggleImg { show: true }).finish();
    let doc = app.add_model(TextDocument::new()).finish();
    let editing = TextEditing::new(doc).with_text("abc").unwrap();
    let s = st.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Column (width: 24, height: 6) {
                if ${ s.show() } {
                    Image (src: img.clone(), frame: (6, 2))
                }
                TextInput (id: "cursor_ed", width: 12, height: 1, border_width: 0) [
                    editing,
                    TextInputCaret::new(),
                ]
            }
        }
    });
    app.render().unwrap();
    let frame1 = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(
        frame1.contains("\x1b[1;1H\x1b_Ga=T"),
        "Expected Kitty image transmit sequence, got {frame1:?}"
    );

    // Hide the image -> next frame must emit Kitty delete sequence (`a=d,d=A,q=2`)!
    st.hide();
    app.render().unwrap();
    let frame2 = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(
        frame2.contains("\x1b_Ga=d,d=A,q=2\x1b\\"),
        "Hiding Kitty image must emit Kitty delete sequence, got {frame2:?}"
    );

    // Focusing TextInput updates hardware cursor state; calling set_text_input(None) + frame_end()
    // with NO cell diff must still flush hardware cursor hide (`\x1b[?25l`) immediately with zero lag!
    let ed = app.world.find_by_id("cursor_ed").unwrap();
    assert!(focus_entity(&mut app.world, ed));
    app.tick();
    assert!(
        app.backend.cursor_position().is_some(),
        "Focusing TextInput must set TUI hardware cursor position"
    );
    app.backend.clear_ansi_output();
    app.backend.set_text_input(None);
    app.backend.frame_end().unwrap();
    let cursor_frame = String::from_utf8_lossy(app.backend.ansi_output()).into_owned();
    assert!(
        cursor_frame.contains("\x1b[?25l"),
        "frame_end() must flush hardware cursor hide immediately when only cursor changed, got {cursor_frame:?}"
    );
}

#[cfg(feature = "tui")]
#[test]
fn tui_canvas_batches_vector_ops_into_high_res_kitty_and_sixel_images() {
    use mirui::ui::widgets::Canvas;

    let populate_canvas = |c: &mut Canvas| {
        // Connected 2-segment polyline exercises round-join coalescing; plus arc, circle & bar.
        c.line(10, 80, 100, 20, 4, ColorToken::Primary);
        c.line(100, 20, 190, 80, 4, ColorToken::Primary);
        c.arc(100, 50, 32, -90, 180, 10, ColorToken::Secondary);
        c.fill_circle(100, 50, 12, ColorToken::Success);
        c.fill_rect(20, 60, 25, 30, ColorToken::Error);
    };

    // Kitty mode: all 4 vector ops in one Canvas must batch into ONE high-res Kitty image.
    let surface = MemoryTuiSurface::builder(30, 10)
        .graphics(TuiGraphics::Kitty)
        .build();
    let mut app = App::new(surface);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (width: 30, height: 10) {
                Canvas (
                    id: "kitty_canvas",
                    frame: (20, 6),
                    bg_color: ColorToken::SurfaceVariant,
                    view_box: (200, 100)
                )
            }
        }
    });
    let canvas_e = app.world.find_by_id("kitty_canvas").unwrap();
    populate_canvas(app.world.get_mut::<Canvas>(canvas_e).unwrap());
    app.render().unwrap();
    let ansi = String::from_utf8_lossy(app.backend.last_ansi_frame());
    let transmit_count = ansi.matches("\x1b_Ga=T,f=32,").count();
    assert_eq!(
        transmit_count, 1,
        "Multi-op Canvas must batch into 1 high-res Kitty image, got {transmit_count}"
    );
    assert!(
        ansi.contains(",z=-1,"),
        "Kitty Canvas image must use z=-1 so overlaid text remains readable"
    );
    // Extract `s=<w>,v=<h>,c=<cols>,r=<rows>` and verify high-res square-pixel aspect ratio.
    let hdr_start = ansi.find("\x1b_Ga=T,f=32,").unwrap();
    let hdr_end = ansi[hdr_start..].find(';').unwrap() + hdr_start;
    let hdr = &ansi[hdr_start..hdr_end];
    let parse_u16 = |key: &str| -> u16 {
        let pos = hdr.find(key).unwrap() + key.len();
        let rest = &hdr[pos..];
        let end = rest.find(',').unwrap_or(rest.len());
        rest[..end].parse::<u16>().unwrap()
    };
    let s = parse_u16("s=");
    let v = parse_u16("v=");
    let c = parse_u16("c=");
    let r = parse_u16("r=");
    assert!(
        s >= c * 4 && v >= r * 8,
        "Kitty Canvas must render at high pixel density (>= 4x8 px/cell), got s={s}, v={v} for {c}x{r} cells ({hdr})"
    );
    // Default cell_aspect = 0.5 => px_per_row == 2 * px_per_col => s / c * 2 == v / r.
    assert_eq!(
        (s / c) * 2,
        v / r,
        "Kitty Canvas must preserve 1:2 cell aspect for isotropic circles ({hdr})"
    );

    // Sixel mode: same multi-op Canvas batches into ONE Sixel sequence.
    let sixel_surface = MemoryTuiSurface::builder(30, 10)
        .graphics(TuiGraphics::Sixel)
        .build();
    let mut sixel_app = App::new(sixel_surface);
    let root2 = sixel_app.spawn_root().id();
    sixel_app.compose(root2, |cx| {
        ui! {
            Column (width: 30, height: 10) {
                Canvas (
                    id: "sixel_canvas",
                    frame: (20, 6),
                    bg_color: ColorToken::SurfaceVariant,
                    view_box: (200, 100)
                )
            }
        }
    });
    let canvas_e2 = sixel_app.world.find_by_id("sixel_canvas").unwrap();
    populate_canvas(sixel_app.world.get_mut::<Canvas>(canvas_e2).unwrap());
    sixel_app.render().unwrap();
    let sixel_ansi = String::from_utf8_lossy(sixel_app.backend.last_ansi_frame());
    assert_eq!(
        sixel_ansi.matches("\x1bP0;1;0q").count(),
        1,
        "Multi-op Canvas in Sixel mode must batch into 1 Sixel sequence"
    );
}

#[cfg(feature = "tui")]
#[test]
fn tui_kitty_canvas_modal_occlusion_updates_and_restores_cleanly() {
    use mirui::app::AppLayer;
    use mirui::ui::layout::Position;
    use mirui::ui::widgets::Canvas;

    #[mirui::model]
    struct ModalToggle {
        #[observe]
        open: bool,
    }
    #[mirui::model]
    impl ModalToggle {
        fn set_open(&mut self, open: bool) {
            self.open = open;
        }
    }

    let surface = MemoryTuiSurface::builder(30, 10)
        .graphics(TuiGraphics::Kitty)
        .build();
    let mut app = App::new(surface);
    let modal = app.add_model(ModalToggle { open: false }).finish();
    let m = modal.share();

    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (width: 30, height: 10) {
                Canvas (
                    id: "modal_canvas",
                    frame: (28, 8),
                    bg_color: ColorToken::SurfaceVariant,
                    view_box: (200, 100)
                )
            }
        }
    });
    let chart_e = app.world.find_by_id("modal_canvas").unwrap();
    {
        let chart = app.world.get_mut::<Canvas>(chart_e).unwrap();
        chart.line(5, 50, 195, 50, 6, ColorToken::Primary);
        chart.arc(100, 50, 35, 0, 360, 8, ColorToken::Secondary);
    }
    let top = app.spawn_layer(AppLayer::Top).id();
    app.compose(top, move |cx| {
        ui! {
            if ${ m.open() } {
                View (
                    position: Position::Absolute,
                    left: 0,
                    top: 0,
                    width: 30,
                    height: 10,
                    bg_color: Color::rgba(0, 0, 0, 140)
                ) {
                    Column (
                        position: Position::Absolute,
                        left: 8,
                        top: 2,
                        width: 14,
                        height: 4,
                        bg_color: ColorToken::Surface,
                        border_width: 1,
                        border_color: ColorToken::Primary
                    ) {
                        Text ("Modal Box")
                    }
                }
            }
        }
    });

    app.render().unwrap();
    let frame1 = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert_eq!(frame1.matches("\x1b_Ga=T,f=32,").count(), 1);

    // Opening the modal dims the backdrop and punches the opaque modal box out of the Kitty image.
    modal.set_open(true);
    app.render().unwrap();
    let frame2 = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(
        frame2.contains("\x1b_Ga=d,d=A,q=2\x1b\\") && frame2.contains("\x1b_Ga=T,f=32,"),
        "Modal overlay must update the Kitty canvas image cleanly"
    );
    assert!(
        app.backend.to_plain_text().contains("Modal Box"),
        "Modal text must render crisply over the punched Kitty canvas"
    );
    assert_ne!(
        frame1, frame2,
        "Dimmed + punched Kitty frame must differ from unobstructed Canvas frame"
    );

    // Closing the modal restores the unobstructed Canvas cleanly.
    modal.set_open(false);
    app.render().unwrap();
    let frame3 = String::from_utf8_lossy(app.backend.last_ansi_frame()).into_owned();
    assert!(frame3.contains("\x1b_Ga=T,f=32,"));
    assert!(!app.backend.to_plain_text().contains("Modal Box"));
}

#[cfg(feature = "tui")]
#[test]
fn tui_native_slider_drags_immediately_on_one_cell_move_and_reaches_full_range() {
    use mirui::surface::{InputEvent, PointerButton, PointerKind};

    #[mirui::model]
    struct SliderState {
        #[observe]
        val: Fixed,
    }
    #[mirui::model]
    impl SliderState {
        fn set(&mut self, v: Fixed) {
            self.val = v;
        }
    }

    let surface = MemoryTuiSurface::builder(30, 5)
        .graphics(TuiGraphics::HalfBlock)
        .build();
    let mut app = App::new(surface);
    let st = app
        .add_model(SliderState {
            val: Fixed::from_int(5),
        })
        .finish();
    let s_val = st.share();
    let s_set = st.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Column (width: 30, height: 5) {
                Slider (
                    id: "freq_slider",
                    frame: (18, 1),
                    min: Fixed::ONE,
                    max: Fixed::from_int(10),
                    value: ${ s_val.val() }
                ) on ValueChanged { s_set.set(event.new); }
            }
        }
    });
    app.render().unwrap();

    // Press at column 9 (middle of 18-col track), then move just 1 column right to column 10!
    // Cell-native drag threshold must activate drag immediately (never requiring > 12 columns).
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(9),
        y: Fixed::ZERO,
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(10),
        y: Fixed::ZERO,
    });
    app.tick();
    assert!(
        st.val() > Fixed::from_int(5),
        "1-column drag on 18-col TUI Slider must immediately start dragging and raise value, got {:?}",
        st.val()
    );

    // Drag to rightmost cell (column 17 of 0..18) -> must reach exact max = 10!
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(17),
        y: Fixed::ZERO,
    });
    app.tick();
    assert_eq!(
        st.val(),
        Fixed::from_int(10),
        "Dragging to rightmost cell of 1-row TUI Slider must reach exact max"
    );

    // Drag to leftmost cell (column 0) and release -> must reach exact min = 1!
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    });
    app.tick();
    assert_eq!(
        st.val(),
        Fixed::ONE,
        "Dragging to leftmost cell of 1-row TUI Slider must reach exact min"
    );
}

#[cfg(feature = "tui")]
#[test]
fn halfblock_uses_lower_half_glyph_when_only_bottom_subpixel_is_painted() {
    use mirui::render::command::DrawCommand;
    use mirui::render::factory::FullFrameFactory;
    use mirui::render::renderer::{DrawRequest, Renderer};
    use mirui::render::tui::TuiRendererFactory;
    use mirui::types::{Color, Point, Rect, Transform, Viewport};

    let mut surf = MemoryTuiSurface::builder(10, 4)
        .graphics(TuiGraphics::HalfBlock)
        .build();
    let mut factory = TuiRendererFactory::new(surf.options());
    let vp = Viewport::new(10, 4, Fixed::ONE);
    {
        let mut r = factory.make(&mut surf, &vp);
        let clip = Rect::new(0, 0, 10, 4);
        // Dark canvas background first.
        let bg = DrawCommand::Fill {
            area: clip,
            transform: Transform::IDENTITY,
            quad: None,
            color: Color::rgb(20, 20, 30),
            radius: Fixed::ZERO,
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&bg, clip)).unwrap();
        // Horizontal line strictly across the bottom half of row 1 (y = 1.75).
        let line = DrawCommand::Line {
            p1: Point::new(Fixed::from_int(1), Fixed::from_f32(1.75)),
            p2: Point::new(Fixed::from_int(8), Fixed::from_f32(1.75)),
            transform: Transform::IDENTITY,
            color: Color::rgb(64, 160, 255),
            width: Fixed::from_f32(0.4),
            opa: 255,
        };
        r.draw_request(&DrawRequest::new(&line, clip)).unwrap();
    }
    mirui::surface::Surface::end_flush(&mut surf).unwrap();
    let cell = surf.grid().get(4, 1).unwrap();
    assert_eq!(
        cell.symbol(),
        "▄",
        "Lower-half-only painted cell must use '▄' with dark bg so Terminal.app never bleeds bright bg above '▀': fg={:?}, bg={:?}",
        cell.fg(),
        cell.bg()
    );
    assert!(cell.fg().b > 180 && cell.bg().b < 60);
}
