use mirui::core::model::SharedValue;
use mirui::input::event::input::{InputEvent, KEY_ESCAPE, KeyModifiers, PhysicalKey};
use mirui::prelude::*;
use mirui::ui::ComputedRect;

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

#[model]
struct ActionLog {
    #[observe]
    count: u32,
    #[observe]
    last: String,
}

#[model]
impl ActionLog {
    fn record(&mut self, action: &str) {
        self.count += 1;
        self.last = String::from(action);
    }
}

#[event]
fn on_keymap(log: model!(ActionLog), event: event!(KeymapTriggered)) {
    log.record(event.action);
}

#[test]
fn keymap_chords_timeout_escape_scope_and_help_bar_layout() {
    let mut app = App::headless(240, 48);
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
            Column (width: 240, height: 48) {
                HelpBar (id: "help")
            }
        }
    });
    app.render().unwrap();

    // HelpBar auto-fills parent width and sizes to inherited line_height.
    let help = app.world.find_by_id("help").unwrap();
    let help_rect = app.world.get::<ComputedRect>(help).unwrap().0;
    assert_eq!(help_rect.w, Fixed::from_int(240));
    assert!(help_rect.h >= Fixed::from_int(8));

    // Active global bindings hide "editor"-scoped Save.
    let active_labels: Vec<&str> = app
        .world
        .resource::<KeymapState>()
        .unwrap()
        .active_bindings()
        .map(|b| b.label)
        .collect();
    assert_eq!(active_labels, vec!["Top", "Files"]);

    // Press 'g' -> buffered prefix narrows active_bindings to "Top".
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
    let narrowed: Vec<&str> = app
        .world
        .resource::<KeymapState>()
        .unwrap()
        .active_bindings()
        .map(|b| b.label)
        .collect();
    assert_eq!(narrowed, vec!["Top"]);

    // Second 'g' within 500ms completes chord "scroll.top".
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

    // 3-key chord: Space -> f -> Escape cancels without firing.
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

    // 3-key chord: Space -> f -> f completes "picker.files".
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

    // Timeout expiration: press 'g', advance 800ms (> 500ms), press 'g' -> does NOT complete on 2nd 'g'.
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

    // Activate "editor" scope -> Ctrl+S triggers "file.save".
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
fn dimension_em_scales_with_font_size() {
    assert_eq!(core::mem::size_of::<Dimension>(), 8);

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
fn dimension_em_animatable_and_keymap_pre_render_expiry() {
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
