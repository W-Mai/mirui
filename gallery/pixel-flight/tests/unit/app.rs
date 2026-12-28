use super::view::FLIGHT_FONT;
use super::*;
use crate::raster::{FlightScene, Palette};
use crate::{flight::View as CameraView, presentation::stage as stage_members};
use mirui::{
    core::model::ModelHandle,
    input::event::input::PhysicalKey,
    render::font::{Font, FontManager, FontToken},
    ui::{ComputedRect, widgets::Text},
};
use mirui_sprite_stack::Camera;
use mirui_sprite_stack::{Pose, StackViewport};

fn assert_hint_fits(world: &mirui::ecs::World) {
    let fits = mirui::gallery::demos::text_fits(world);
    assert!(!fits.is_empty());
    for fit in fits {
        assert!(!fit.overflows(0), "{} exceeds its text bounds", fit.text);
    }
}

#[mirui::event]
fn host_key(_event: event!(Key), counter: res!(mut u32)) -> bool {
    *counter += 1;
    true
}

#[test]
fn flight_shares_the_hosts_font_manager_and_only_consumes_applied_keys() {
    let mut app = App::headless(128, 128);
    let root = app.spawn_root().id();
    let fonts = app.world.resource::<FontManager>().unwrap();
    fonts.add_static("host-font", Font::default());
    let original = fonts.resolve(FontToken::Default.cache_key());
    let host_font = fonts.resolve("host-font");
    let model = setup_app(&mut app, root);
    let fonts = app.world.resource::<FontManager>().unwrap();
    assert!(
        fonts
            .resolve(FontToken::Default.cache_key())
            .ptr_eq(&original)
    );
    assert!(!fonts.resolve(FLIGHT_FONT.cache_key()).ptr_eq(&original));
    assert!(fonts.resolve("host-font").ptr_eq(&host_font));

    app.add_resource(0u32);
    app.on_event(Key::EVENT, host_key::callback());
    let mut send = |physical, pressed, repeat| {
        let key = Key {
            physical: Some(physical),
            code: 0,
            pressed,
            modifiers: None,
            repeat: Some(repeat),
        };
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &key.into(), 1, 128, 128);
        *app.world.resource::<u32>().unwrap()
    };
    model.set_autoplay(true);
    assert_eq!(send(PhysicalKey::Space, true, false), 1);
    assert_eq!(model.view(), CameraView::Overhead);
    model.set_autoplay(false);
    assert_eq!(send(PhysicalKey::Space, true, false), 1);
    assert_eq!(model.view(), CameraView::Chase);
    assert_eq!(send(PhysicalKey::Space, true, true), 2);
    assert_eq!(send(PhysicalKey::Space, false, false), 3);
    model.set_visible(false);
    assert_eq!(send(PhysicalKey::Space, true, false), 4);
}

#[test]
fn pointer_uses_the_presented_frame_at_a_fractional_scale_boundary() {
    let dimensions = [Fixed::from_ratio(257, 2), Fixed::from_int(128)];
    let point = [Fixed::from_int(39), Fixed::from_int(64)];
    let (size, pointer) = Profile::Compact.frame_input(dimensions, Some(point));
    assert_eq!(size, [65, 64]);
    assert_eq!(pointer, Some([Fixed::from_int(20), Fixed::from_int(32)]));
}

#[test]
fn additional_scene_viewports_share_one_simulation_step() {
    #[mirui::compose]
    fn minimap(game: model!(FlightModel)) -> Entity {
        let stage = game.stage();
        ui! {
            StackViewport (
                frame: 16,
                stage: stage,
                camera: ${
                    Camera {
                        center: game.player_position(),
                        range: Fixed::from_int(8),
                        ..Camera::overhead()
                    }
                }
            )
        }
    }
    let mut app = App::headless(40, 64);
    let root = app.spawn_root().id();
    let game = setup_compact_app(&mut app, root);
    let map = app.compose(root, minimap(game.clone()));
    app.prepare_text_layout().unwrap();
    app.snapshot().unwrap();
    let rev = game.revision();
    app.tick();
    assert_eq!(game.revision(), rev + 1);
    app.snapshot().unwrap();
    assert_eq!(game.revision(), rev + 1);
    assert_eq!(
        app.world.get::<StackViewport>(map).unwrap().camera.center,
        game.player_position()
    );
}

#[test]
fn moving_and_removing_the_ground_keeps_the_scene_and_cameras_live() {
    let mut app = App::headless(128, 128);
    let root = app.spawn_root().id();
    let game = setup_compact_app(&mut app, root);
    game.key(PhysicalKey::KeyE, true, false);
    for _ in 0..45 {
        game.advance(32, 128, 128, None);
    }
    app.tick();
    let stage = game.stage();
    let frame = |app: &mut App<_>| app.snapshot().unwrap().unwrap();
    let differs = |a: &mirui::render::texture::Texture, b: &mirui::render::texture::Texture| {
        a.read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .zip(b.read_pixels().unwrap().bytes())
            .any(|(a, b)| a != b)
    };
    let original = frame(&mut app);
    game.set_focus(false);
    let mut moved = Pose::at(123, 26, 17);
    moved.yaw = Fixed::from_int(90);
    game.place_ground(Some(moved));
    app.tick();
    let raised = frame(&mut app);
    assert!(differs(&original, &raised));
    let position = game.read(|game| game.flight.jets[0].position);
    let terrain = app.world.query::<stage_members::FlightTerrain>();
    let (entity, _) = terrain.iter().next().unwrap();
    let ground = app
        .world
        .get::<mirui_sprite_stack::StackVisual>(entity)
        .unwrap();
    assert_eq!(ground.pose(), moved);
    let [x, y, _] = position;
    let expected = ground
        .geometry()
        .with_field(|field| {
            let coordinate = |value: Fixed| Fixed::from_int(value.trunc_to_int());
            let dx = coordinate(x) - moved.position[0];
            let dz = -coordinate(y) - moved.position[2];
            let (sin, cos) = (Fixed::sin_deg(moved.yaw), Fixed::cos_deg(moved.yaw));
            let i = field
                .address_at(dx * cos - dz * sin, dx * sin + dz * cos)
                .unwrap();
            Fixed::from_int(i32::from(field.levels()[i])) + moved.position[1]
        })
        .unwrap();
    let sampled = game.read(|game| {
        game.terrain
            .at(game.ground_pose)
            .height(x.trunc_to_int(), y.trunc_to_int())
    });
    assert_eq!(sampled, expected);
    game.place_ground(Some(Pose::default()));
    app.tick();
    assert!(!differs(&original, &frame(&mut app)));
    game.place_ground(Some(moved));
    app.tick();
    game.set_focus(true);
    let rev = game.revision();
    game.advance(32, 128, 128, None);
    assert_eq!(game.revision(), rev + 1);
    assert_ne!(game.read(|game| game.flight.jets[0].position), position);
    let with_ground = frame(&mut app);
    game.place_ground(None);
    app.tick();
    assert_eq!(stage.len(), 1);
    let no_ground = frame(&mut app);
    assert!(differs(&with_ground, &no_ground));
    let p = game.read(|game| game.flight.jets[0].position);
    game.select_view(CameraView::Chase);
    for _ in 0..32 {
        game.advance(32, 128, 128, None);
    }
    assert_ne!(game.read(|game| game.flight.jets[0].position), p);
    assert!(differs(&no_ground, &frame(&mut app)));
}

#[test]
fn lighting_updates_palette_without_allocating() {
    use crate::raster::Daylight;
    let mut scene = FlightScene::new(Palette::shared(Daylight::Day));
    for day in [Daylight::Sunset, Daylight::Night, Daylight::Day] {
        assert_eq!(
            crate::test_support::tracked_allocations(|| scene.set_daylight(day)),
            0,
        );
        assert_eq!(scene.palette.day, day);
    }
}
#[test]
fn autoplay_reuses_flight_and_camera_without_allocating() {
    let mut scene = FlightModel::with_profile(32, 32, Profile::Compact);
    let position = scene.flight.jets[0].position;
    scene.press();
    scene.key(PhysicalKey::ShiftLeft, true, false);
    scene.set_autoplay(true);
    assert!(!scene.flight.controls.holding);
    assert_eq!(scene.flight.controls.keys, 0);
    let allocations = crate::test_support::tracked_allocations(|| {
        for expected in [CameraView::Chase, CameraView::Cockpit, CameraView::Overhead] {
            let before = scene.view();
            for _ in 0..239 {
                scene.advance(50, 32, 32, Some([Fixed::ONE; 2]));
            }
            assert_eq!(scene.view(), before);
            scene.set_autoplay(true);
            scene.key(PhysicalKey::Space, true, false);
            scene.key(PhysicalKey::ShiftLeft, true, false);
            scene.press();
            scene.advance(50, 32, 32, Some([Fixed::ONE; 2]));
            assert_eq!(scene.view(), expected);
            assert_eq!(scene.view_elapsed_ms, 0);
            assert_eq!(scene.flight.controls.keys, 0);
            assert!(!scene.flight.controls.holding);
            assert!(scene.flight.controls.pointer.is_none());
        }
    });
    assert_eq!(allocations, 0);
    assert_ne!(scene.flight.jets[0].position, position);
    scene.set_autoplay(false);
    scene.key(PhysicalKey::Space, true, false);
    assert_eq!(scene.view(), CameraView::Chase);
    scene.key(PhysicalKey::ShiftLeft, true, false);
    assert_ne!(scene.flight.controls.keys, 0);
}
#[test]
fn autoplay_pauses_and_uses_the_same_clamped_simulation_time() {
    let mut scene = FlightModel::with_profile(32, 32, Profile::Compact);
    scene.set_autoplay(true);
    for _ in 0..239 {
        scene.advance(50, 32, 32, None);
    }
    let time = scene.flight.time;
    let revision = scene.revision;
    scene.set_focus(false);
    scene.advance(u32::MAX, 32, 32, None);
    scene.set_focus(true);
    scene.set_visible(false);
    scene.advance(u32::MAX, 32, 32, None);
    scene.set_visible(true);
    scene.advance(u32::MAX, 0, 128, None);
    assert_eq!(scene.flight.time, time);
    assert_eq!(scene.revision, revision);
    assert_eq!(scene.view(), CameraView::Overhead);
    scene.advance(u32::MAX, 32, 32, None);
    assert_eq!(scene.view(), CameraView::Chase);
    assert_eq!(scene.view_elapsed_ms, 0);
    assert_eq!(scene.flight.time, Fixed::from_int(12));
    let position = scene.flight.jets[0].position;
    scene.set_autoplay(false);
    assert_eq!(scene.view(), CameraView::Chase);
    assert_eq!(scene.flight.jets[0].position, position);
    scene.set_autoplay(true);
    scene.advance(0, 32, 32, None);
    assert_eq!(scene.view_elapsed_ms, 0);
}
#[test]
fn compact_keeps_all_views_and_bounds_workspaces_across_resizes() {
    use crate::raster::{Frame, PlacedAircraft, tests::reference::Raster};
    use mirui::render::texture::ColorFormat;

    let mut scene = FlightModel::with_profile(128, 128, Profile::Compact);
    assert_eq!(Profile::Compact.scene_size(128, 128), (128, 128, 1));
    for (width, height) in [
        (128, 128),
        (160, 128),
        (128, 160),
        (320, 240),
        (64, 64),
        (800, 600),
    ] {
        let (w, h, _) = Profile::Compact.scene_size(width, height);
        let mut raster = Raster::new([w, h], true).unwrap();
        let mut frame = Frame::with_format(w, h, ColorFormat::RGB565).unwrap();
        let mut draw = |scene: &FlightModel| {
            raster.render(
                &mut frame,
                &scene.terrain,
                &scene.flight,
                &PlacedAircraft::from_flight(&scene.flight),
            );
        };
        for view in [CameraView::Overhead, CameraView::Chase, CameraView::Cockpit] {
            scene.select_view(view);
            scene.advance(16, width, height, None);
            draw(&scene);
            let allocations = crate::test_support::tracked_allocations(|| {
                for _ in 0..8 {
                    scene.advance(16, width, height, None);
                    draw(&scene);
                }
            });
            assert_eq!(allocations, 0);
        }
        assert!(w <= 128 && h <= 128);
        assert!(scene.resident_bytes() + raster.bytes() + frame.bytes() < 128 * 1024);
    }
    let mut app = App::headless(128, 128);
    let root = app.spawn_root().id();
    let model = setup_compact_app(&mut app, root);
    for view in [CameraView::Overhead, CameraView::Chase, CameraView::Cockpit] {
        model.select_view(view);
        app.render().unwrap();
        assert!(model.resident_bytes() < 128 * 1024);
        assert_hint_fits(&app.world);
        assert!(
            app.world
                .find_by_id("flight_mode")
                .and_then(|e| app.world.get::<ComputedRect>(e))
                .is_some()
        );
        for (_, (_, bounds)) in app.world.query::<(Text, ComputedRect)>().iter() {
            let rect = bounds.0;
            assert!(rect.y >= Fixed::ZERO && rect.y + rect.h <= Fixed::from_int(126));
        }
    }
}
#[test]
fn host_focus_and_key_repeats_do_not_leave_stuck_controls() {
    let mut scene = FlightModel::new(640, 360);
    scene.key(PhysicalKey::Space, true, false);
    assert_eq!(scene.view(), CameraView::Chase);
    scene.key(PhysicalKey::Space, true, true);
    assert_eq!(scene.view(), CameraView::Chase);
    scene.key(PhysicalKey::ShiftLeft, true, false);
    scene.press();
    scene.set_focus(false);
    assert_eq!(scene.flight.controls.keys, 0);
    assert!(!scene.flight.controls.holding);
    let before = scene.flight.time;
    scene.advance(16, 640, 360, None);
    assert_eq!(scene.flight.time, before);
    scene.set_focus(true);
    scene.advance(16, 640, 360, None);
    assert!(scene.flight.time > before);
    assert!(scene.resident_bytes() < 16 * 1024 * 1024);
}
#[test]
fn app_delivers_flight_keys_and_resize_preserves_state() {
    let mut app = App::headless(640, 360);
    let root = app.spawn_root().id();
    let model = setup_app(&mut app, root);
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
    assert_hint_fits(&app.world);
    for (width, height) in [(480, 320), (640, 360), (1280, 720), (720, 960)] {
        let mut preview = App::headless(width, height);
        let root = preview.spawn_root().id();
        let state = setup_app(&mut preview, root);
        for view in [CameraView::Overhead, CameraView::Chase, CameraView::Cockpit] {
            state.select_view(view);
            preview.prepare_text_layout().unwrap();
            preview.render().unwrap();
            for (_, (_, bounds)) in preview.world.query::<(Text, ComputedRect)>().iter() {
                let r = bounds.0;
                assert!(
                    r.x >= Fixed::ZERO
                        && r.y >= Fixed::ZERO
                        && r.x + r.w <= Fixed::from(width)
                        && r.y + r.h <= Fixed::from(height),
                    "{width}x{height}: {r:?}"
                );
            }
            for id in ["flight_course", "flight_mode", "flight_tip"] {
                let entity = preview.world.find_by_id(id).unwrap();
                let rect = preview.world.get::<ComputedRect>(entity).unwrap().0;
                assert!(rect.x >= Fixed::ZERO && rect.y >= Fixed::ZERO);
                assert!(rect.x + rect.w <= Fixed::from_int(i32::from(width)));
                assert!(rect.y + rect.h <= Fixed::from_int(i32::from(height) - 18));
            }
            assert_hint_fits(&preview.world);
        }
    }
    let key = Key {
        physical: Some(PhysicalKey::Space),
        code: mirui::input::event::input::KEY_UNKNOWN,
        pressed: true,
        modifiers: Some(Default::default()),
        repeat: Some(false),
    };
    mirui::input::event::dispatch_input(&mut app.world, Some(root), &key.into(), 1, 640, 360);
    assert_eq!(model.view(), CameraView::Chase);
    let mut scene = FlightModel::new(640, 360);
    scene.select_view(CameraView::Cockpit);
    scene.key(PhysicalKey::KeyT, true, false);
    let day = scene.day;
    scene.advance(16, 960, 600, None);
    assert_eq!(scene.view(), CameraView::Cockpit);
    assert_eq!(scene.day, day);
    assert!(scene.resident_bytes() < 16 * 1024 * 1024);
}

impl FlightModelHandle {
    fn place_ground(&self, pose: Option<Pose>) {
        use mirui::core::model::ModelHandle;

        self.update(|value| {
            value.ground_pose = pose;
            value.revision = value.revision.wrapping_add(1);
        });
    }
}

#[test]
fn touch_flight_drags_cancel_and_release_without_leaking_into_taps() {
    use crate::flight::Pad;
    use mirui::input::event::input::{InputEvent, PointerButton, PointerKind};
    let mut app = App::headless(320, 240);
    app.advance_clock_ns(0);
    let root = app.spawn_root().id();
    let game = setup_compact_app(&mut app, root);
    app.advance_ms(0);
    for _ in 0..50 {
        game.advance(50, 320, 240, None);
    }
    app.prepare_text_layout().unwrap();
    app.render().unwrap();
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    let down = |x, y| InputEvent::PointerDown {
        kind,
        id: 0,
        button,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    };
    let drag = |x, y| InputEvent::PointerMove {
        kind,
        id: 0,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    };
    let up = |x, y| InputEvent::PointerUp {
        kind,
        id: 0,
        button,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    };
    let cancel = |x, y| InputEvent::PointerCancel {
        kind,
        id: 0,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    };
    let held = || game.read(|m| m.flight.controls.contact.map(|(_, pad)| pad));
    app.send_input(down(266, 21));
    assert_eq!(held(), Some(Pad::Camera));
    app.send_input(up(266, 21));
    assert_eq!(game.view(), CameraView::Chase);
    app.send_input(down(299, 21)).send_input(up(299, 21));
    assert!(game.paused());
    let pose = game.player_position();
    app.send_input(down(266, 21))
        .send_input(up(266, 21))
        .advance_ms(32);
    assert_eq!(game.view(), CameraView::Chase);
    assert_eq!(game.player_position(), pose);
    game.key(PhysicalKey::KeyP, true, false);
    assert!(!game.paused());
    app.send_input(down(33, 207))
        .send_input(drag(93, 174))
        .advance_ms(16);
    assert!(game.read(|m| m.flight.controls.stick_id.is_some()));
    let [x, y] = game.read(|m| m.flight.controls.stick);
    assert!(x.is_positive() && y < Fixed::ZERO);
    app.send_input(InputEvent::PointerDown {
        kind,
        id: 1,
        button,
        x: Fixed::from_int(293),
        y: Fixed::from_int(213),
    })
    .advance_ms(32);
    assert_eq!(held(), Some(Pad::Boost));
    assert_eq!(game.read(|m| m.flight.controls.stick), [x, y]);
    app.send_input(up(93, 174)).advance_ms(16);
    assert_eq!(held(), Some(Pad::Boost));
    app.send_input(InputEvent::PointerCancel {
        kind,
        id: 1,
        x: Fixed::from_int(293),
        y: Fixed::from_int(213),
    });
    assert!(held().is_none());
    assert_eq!(game.read(|m| m.flight.controls.stick), [Fixed::ZERO; 2]);
    app.send_input(down(33, 207))
        .send_input(drag(76, 125))
        .send_input(cancel(76, 125))
        .advance_ms(16);
    assert!(held().is_none());
    assert!(game.read(|m| m.flight.controls.stick_id.is_none()));
    app.send_input(down(293, 213)).advance_ms(48);
    assert!(game.read(|m| m.flight.boost.is_positive()));
    app.send_input(cancel(293, 213));
    assert!(held().is_none());
    app.send_input(down(248, 213)).send_input(up(134, 100));
    assert!(game.read(|m| m.flight.jets[0].stunt < Fixed::ZERO));
    app.send_input(down(116, 62))
        .send_input(drag(186, 92))
        .send_input(up(186, 92));
    assert!(game.read(|m| m.flight.jets[0].stunt < Fixed::ZERO));
    app.send_input(down(116, 62))
        .send_input(drag(186, 92))
        .send_input(drag(116, 62))
        .send_input(up(116, 62));
    assert!(
        game.read(|m| m.flight.jets[0].stunt < Fixed::ZERO),
        "Returning to the start of a swipe is still steering"
    );
    app.send_input(down(33, 207)).send_input(drag(4, 206));
    app.send_input(InputEvent::PointerDown {
        kind,
        id: 1,
        button,
        x: Fixed::from_int(248),
        y: Fixed::from_int(213),
    });
    app.send_input(InputEvent::PointerUp {
        kind,
        id: 1,
        button,
        x: Fixed::from_int(248),
        y: Fixed::from_int(213),
    });
    assert!(game.read(|m| m.flight.controls.stick_id.is_some()));
    app.send_input(up(4, 206));
    assert!(game.read(|m| m.flight.jets[0].stunt >= Fixed::ZERO));
    app.send_input(down(293, 213));
    game.set_focus(false);
    assert!(held().is_none());
    game.set_focus(true);
    app.send_input(up(293, 213));
    app.send_input(down(104, 64))
        .send_input(drag(178, 68))
        .advance_ms(16);
    app.send_input(up(178, 68)).advance_ms(16);
    assert!(!game.read(|m| m.flight.controls.holding));
}

#[test]
fn tiny_screen_stacks_the_camera_beside_the_instruments() {
    use crate::flight::Pad;
    use mirui::types::{Point, Rect};
    let rect = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(128),
        Fixed::from_int(128),
    );
    let deck = super::pad::Deck::new(rect);
    let hit = |x: i32, y: i32| deck.hit(Point::new(Fixed::from_int(x), Fixed::from_int(y)));
    assert_eq!(hit(112, 16), Some(Pad::Pause));
    assert_eq!(hit(112, 44), Some(Pad::Camera));
    assert_eq!(hit(85, 23), None);
}

#[test]
fn a_paused_flight_can_be_configured_by_touch_without_advancing() {
    use crate::presentation::palette::Daylight;
    use mirui::core::i18n::{I18n, Locale};
    use mirui::input::event::input::{InputEvent, PointerButton, PointerKind};
    for language in ["en", "zh"] {
        for (w, h) in [
            (480, 320),
            (240, 240),
            (320, 240),
            (240, 320),
            (128, 128),
            (1280, 720),
            (96, 96),
        ] {
            let mut app = App::headless(w, h);
            app.advance_clock_ns(0);
            let root = app.spawn_root().id();
            let game = if w >= 480 {
                setup_app(&mut app, root)
            } else {
                setup_compact_app(&mut app, root)
            };
            app.world
                .resource::<I18n>()
                .unwrap()
                .set_locale(Locale::from_tag(language).unwrap());
            app.advance_ms(50);
            app.prepare_text_layout().unwrap();
            app.render().unwrap();
            assert_hint_fits(&app.world);
            if w >= 320 {
                let bounds = |id| {
                    app.world
                        .get::<ComputedRect>(app.world.find_by_id(id).unwrap())
                        .unwrap()
                        .0
                };
                let dial = bounds("flight_course");
                let tip = bounds("flight_tip");
                let camera_left = Fixed::from(w - 18) - Fixed::from(w.min(h)) / 5;
                assert_eq!(dial.y, tip.y, "{w}x{h}");
                assert!(
                    dial.x + dial.w < tip.x && tip.x + tip.w < camera_left,
                    "{language} {w}x{h}: {tip:?}"
                );
            }
            let (kind, id, button) = (PointerKind::Touch, 0, PointerButton::Primary);
            let pause = (h.min(w) / 20).clamp(12, 25) + if w.min(h) < 185 { 4 } else { 9 };
            let (x, y) = (Fixed::from(w - pause), Fixed::from(pause));
            app.send_input(InputEvent::PointerDown {
                kind,
                id,
                button,
                x,
                y,
            })
            .advance_ms(20)
            .send_input(InputEvent::PointerUp {
                kind,
                id,
                button,
                x,
                y,
            })
            .advance_ms(18);
            app.render_dirty().unwrap();
            assert!(game.paused(), "{w}x{h}");
            let position = game.player_position();
            let controls = [
                "flight_time",
                "flight_team",
                "flight_layers",
                "flight_camera",
                "flight_resume",
            ];
            for (i, key) in controls.iter().enumerate() {
                let e = app.world.find_by_id(key).unwrap();
                let bounds = app.world.get::<ComputedRect>(e).unwrap().0;
                let (x, y) = (bounds.x + bounds.w / 2, bounds.y + bounds.h / 2);
                assert_eq!(app.hit_test(x, y), Some(e), "{key} {w}x{h} {bounds:?}");
                assert_hint_fits(&app.world);
                assert!(
                    bounds.x >= Fixed::ZERO
                        && bounds.y >= Fixed::ZERO
                        && bounds.x + bounds.w <= Fixed::from(w)
                        && bounds.y + bounds.h <= Fixed::from(h),
                    "{key} {w}x{h} {bounds:?}"
                );
                if i == 0 {
                    app.send_input(InputEvent::PointerDown {
                        kind,
                        id,
                        button,
                        x,
                        y,
                    })
                    .advance_ms(28)
                    .send_input(InputEvent::PointerCancel { kind, id, x, y });
                    let outside = Fixed::ONE;
                    app.send_input(InputEvent::PointerDown {
                        kind,
                        id,
                        button,
                        x,
                        y,
                    })
                    .advance_ms(22)
                    .send_input(InputEvent::PointerMove {
                        kind,
                        id,
                        x: outside,
                        y: outside,
                    })
                    .advance_ms(16)
                    .send_input(InputEvent::PointerUp {
                        kind,
                        id,
                        button,
                        x: outside,
                        y: outside,
                    });
                    assert_eq!(game.daylight(), Daylight::Day);
                    assert!(game.paused());
                }
                app.send_input(InputEvent::PointerDown {
                    kind,
                    id,
                    button,
                    x,
                    y,
                })
                .advance_ms(32)
                .send_input(InputEvent::PointerUp {
                    kind,
                    id,
                    button,
                    x,
                    y,
                });
                if i == 4 {
                    assert!(!game.paused(), "{key} {w}x{h}");
                    break;
                }
                app.advance_ms(40);
                app.render_dirty().unwrap();
                assert!(game.paused());
                assert_eq!(game.player_position(), position);
                match i {
                    0 => assert_eq!(game.daylight(), Daylight::Sunset, "{w}x{h}"),
                    1 => assert_eq!(game.formation(), 2),
                    2 => assert!(game.exploded()),
                    3 => assert_eq!(game.view(), CameraView::Chase),
                    _ => unreachable!(),
                }
            }
            app.advance_ms(32);
            assert_ne!(game.player_position(), position);
            assert!(game.read(|model| model.flight.spread > Fixed::ONE));
            game.key(PhysicalKey::KeyE, true, false);
            assert!(!game.exploded());
            assert_eq!(game.formation(), 2);
        }
    }
}
#[test]
fn bearing_wraps_clockwise_at_north_and_does_not_follow_the_chase_camera() {
    use crate::math::TAU;
    let mut model = FlightModel::with_profile(128, 128, Profile::Compact);
    for (parts, expected, name) in [
        (0, 0, "N"),
        (1, 45, "NE"),
        (2, 90, "E"),
        (3, 135, "SE"),
        (4, 180, "S"),
        (5, 225, "SW"),
        (-2, 270, "W"),
        (-1, 315, "NW"),
        (8, 0, "N"),
        (26, 90, "E"),
    ] {
        model.flight.jets[0].yaw = TAU * parts / 8;
        for view in [CameraView::Overhead, CameraView::Chase, CameraView::Cockpit] {
            model.select_view(view);
            assert_eq!(model.heading(), expected);
            assert_eq!(super::dials::cardinal(model.heading()), name);
        }
    }
    model.flight.jets[0].yaw = TAU - Fixed::from_bits(1);
    assert_eq!(model.heading(), 0);
}

#[test]
fn warmed_flight_instruments_reuse_their_storage() {
    for (w, h) in [(128, 128), (320, 240), (480, 320)] {
        let mut app = App::headless(w, h);
        app.advance_clock_ns(0);
        let root = app.spawn_root().id();
        let game = if w >= 480 {
            setup_app(&mut app, root)
        } else {
            setup_compact_app(&mut app, root)
        };
        app.prepare_text_layout().unwrap();
        for _ in 0..8 {
            app.advance_ms(16);
            app.render_dirty().unwrap();
        }
        game.key(PhysicalKey::ArrowRight, true, false);
        let mut step = || {
            app.advance_ms(32);
            app.render_dirty().unwrap();
        };
        for _ in 0..18 {
            step();
        }
        let initial = game.heading();
        let stats = crate::test_support::tracked_storage(|| {
            for _ in 0..12 {
                step();
            }
        });
        assert_ne!(initial, game.heading());
        assert_eq!(stats.count, 0, "{w}x{h}: {stats:?}");
    }
}
