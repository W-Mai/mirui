use super::*;
use crate::core::i18n::Locale;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::surface::framebuf::FramebufSurface;

fn mounted_game() -> (TestApp, MarbleModelHandle) {
    let mut app = App::builder(FramebufSurface::headless(240, 240))
        .manual_clock()
        .config(
            crate::app::AppConfig::default()
                .text_layout_limits(crate::text::TextLayoutLimits::EMBEDDED),
        )
        .rasterizer(SwRasterizer::BASIC)
        .build();
    #[cfg(feature = "audio")]
    app.add_plugin(crate::app::plugins::AudioPlugin::new(
        crate::audio::SilentAudioSink::default(),
        audio_bank(),
    ));
    app.set_locale(Locale::EnUs);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    let board = app.find_by_id("marble_play_board").unwrap();
    let model = app.world.get::<MarbleBoard>(board).unwrap().model.clone();
    (app, model)
}

#[track_caller]
fn settle(app: &mut TestApp) {
    for _ in 0..3 {
        if let Err(err) = app.advance_clock_ns(16_000_000).try_step() {
            panic!(
                "{err:?} at {:?}, text failure {:?}",
                app.backend.viewport().logical_size(),
                app.last_text_layout_failure(),
            );
        }
    }
}

fn tap(app: &mut TestApp, id: &str, percent: (i32, i32)) {
    let entity = app.find_by_id(id).unwrap();
    assert!(!is_hidden_in_tree(&app.world, entity), "{id}");
    let r = app.rect_of(entity).unwrap();
    let (width, height) = app.backend.viewport().logical_size();
    assert!(
        r.x >= 0
            && r.y >= 0
            && r.w >= 22
            && r.h >= 22
            && r.x + r.w <= i32::from(width)
            && r.y + r.h <= i32::from(height),
        "{id} at {width}x{height} {r:?}"
    );
    let x = r.x + r.w * Fixed::from_ratio(percent.0, 100);
    let y = r.y + r.h * Fixed::from_ratio(percent.1, 100);
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    app.send_input(InputEvent::PointerDown {
        kind,
        id: 1,
        button,
        x,
        y,
    });
    app.send_input(InputEvent::PointerUp {
        kind,
        id: 1,
        button,
        x,
        y,
    });
    settle(app);
}

#[test]
fn continuous_tempo_drag_reuses_the_embedded_text_budget() {
    let (mut app, model) = mounted_game();
    model.set_page(Page::Settings);
    settle(&mut app);
    let slider = app.find_by_id("marble_setting_bpm_control").unwrap();
    let r = app.rect_of(slider).unwrap();
    let y = r.y + r.h / 2;
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    let id = 1;
    app.send_input(InputEvent::PointerDown {
        kind,
        button,
        id,
        x: r.x,
        y,
    });
    for offset in 1..=r.w.to_int() {
        app.send_input(InputEvent::PointerMove {
            kind,
            id,
            x: r.x + Fixed::from_int(offset),
            y,
        });
        let result = app.advance_clock_ns(16_000_000).try_step();
        assert!(
            result.is_ok(),
            "drag offset {offset} returned {result:?}, {:?}",
            app.last_text_layout_failure()
        );
    }
    app.send_input(InputEvent::PointerUp {
        kind,
        button,
        id,
        x: r.x + r.w,
        y,
    });
    app.try_step().unwrap();
    assert_eq!(model.bpm(), 160);
}

#[test]
fn settings_and_scenes_keep_distinct_touch_targets_after_reflow() {
    let (mut app, model) = mounted_game();
    for (width, height) in [
        (240, 240),
        (320, 240),
        (240, 320),
        (480, 320),
        (480, 240),
        (449, 320),
        (450, 288),
        (241, 301),
    ] {
        app.resize(width, height);
        model.set_page(Page::Settings);
        settle(&mut app);
        let rect = |id| app.rect_of(app.find_by_id(id).unwrap()).unwrap();
        let panel = rect("marble_settings_panel");
        let mut bottom = panel.y;
        for (label, control, slider) in [
            (
                "marble_setting_gravity",
                "marble_setting_gravity_control",
                true,
            ),
            ("marble_setting_bpm", "marble_setting_bpm_control", true),
            (
                "marble_setting_trails",
                "marble_setting_trails_control",
                false,
            ),
            (
                "marble_setting_feedback",
                "marble_setting_feedback_control",
                false,
            ),
        ] {
            let caption = rect(label);
            let hit = rect(control);
            assert!(
                caption.y >= bottom && hit.y >= bottom,
                "{control} overlaps at {width}x{height}"
            );
            assert!(
                hit.h >= 28 && hit.w >= 54 && hit.intersect(&panel) == Some(hit),
                "{control} {hit:?}"
            );
            let right = panel.x + panel.w - (hit.x + hit.w);
            assert!(
                (right - (caption.x - panel.x)).abs() <= Fixed::ONE,
                "{control} at {width}x{height} {hit:?}"
            );
            if slider {
                assert!(caption.y + caption.h <= hit.y);
                assert_eq!(caption.x, hit.x);
            } else {
                assert!(caption.x + caption.w <= hit.x);
            }
            bottom = hit.y + hit.h;
        }
        model.set_page(Page::Scenes);
        settle(&mut app);
        let rect = |id| app.rect_of(app.find_by_id(id).unwrap()).unwrap();
        let page = rect("marble_scene_board");
        let cards = [
            "marble_scene_card_0",
            "marble_scene_card_1",
            "marble_scene_card_2",
        ]
        .map(rect);
        let left = cards[0].x - page.x;
        let right = page.x + page.w - (cards[2].x + cards[2].w);
        assert!(
            (right - left).abs() <= Fixed::ONE,
            "scene margins at {width}x{height} {cards:?}"
        );
        for (i, card) in cards.iter().enumerate() {
            assert!(
                card.w >= 120 && card.h >= 50 && card.intersect(&page) == Some(*card),
                "scene {i} at {width}x{height} {card:?}"
            );
            assert!(
                cards[..i]
                    .iter()
                    .all(|other| card.intersect(other).is_none())
            );
        }
    }
}

#[test]
fn touch_controls_and_board_follow_the_same_game_across_device_sizes() {
    let (mut app, model) = mounted_game();
    settle(&mut app);
    let mid = (50, 50);
    tap(&mut app, "marble_status_bar", mid);
    assert!(model.details());
    tap(&mut app, "marble_status_bar", mid);
    assert!(!model.details());
    #[cfg(feature = "audio")]
    {
        tap(&mut app, "marble_audio", mid);
        assert!(!app.audio().unwrap().state().unwrap().muted);
        tap(&mut app, "marble_record", mid);
        assert!(model.recording());
        tap(&mut app, "marble_record", mid);
    }
    let mut last = model.scene();
    for (width, height) in [(240, 240), (320, 240), (240, 320), (480, 320)] {
        app.set_locale(if height > width {
            Locale::ZhCn
        } else {
            Locale::EnUs
        });
        app.resize(width, height);
        settle(&mut app);
        assert_eq!(model.viewport(), (width, height));
        assert_eq!(model.scene(), last);
        if width < 480 {
            let rect = |id: &str| app.rect_of(app.find_by_id(id).unwrap()).unwrap();
            let settings = rect("marble_nav_settings");
            let drop = rect("marble_drop");
            let first = rect(if cfg!(feature = "audio") {
                "marble_audio"
            } else {
                "marble_pause"
            });
            assert!(settings.x + settings.w >= i32::from(width) - 5);
            assert!(first.x <= 5 && drop.x + drop.w >= i32::from(width) - 5);
        }
        tap(&mut app, "marble_play_board", (80, 24));
        assert_eq!(model.selected_letter(), b'B');
        tap(&mut app, "marble_drop", mid);
        assert_eq!(model.ball_count(), 6);
        tap(&mut app, "marble_pause", mid);
        assert!(model.paused());
        tap(&mut app, "marble_nav_edit", mid);
        assert_eq!(model.page(), Page::Edit);
        tap(&mut app, "marble_properties", mid);
        assert!(model.inspector());
        tap(&mut app, "marble_color_5", mid);
        assert_eq!(
            model.selected_color(),
            crate::gallery::play::marble::PALETTE[5]
        );
        let pitch = model.selected_pitch();
        tap(&mut app, "marble_pitch_up", mid);
        assert_ne!(model.selected_pitch(), pitch);
        // The outgoing and incoming labels share a fixed cache during
        // reflow, including the inspector and localized audio controls.
        app.set_locale(Locale::ZhCn);
        settle(&mut app);
        app.set_locale(Locale::EnUs);
        settle(&mut app);
        app.resize(height, width);
        settle(&mut app);
        assert!(model.inspector());
        assert_eq!(model.selected_letter(), b'B');
        assert!(model.paused());
        assert_eq!(model.ball_count(), 6);
        tap(&mut app, "marble_inspector_close", mid);
        assert!(!model.inspector());
        tap(&mut app, "marble_nav_settings", mid);
        app.resize(width, height);
        settle(&mut app);
        let trails = model.trails();
        tap(&mut app, "marble_setting_trails_control", mid);
        assert_eq!(model.trails(), !trails);
        tap(&mut app, "marble_setting_trails", mid);
        assert_eq!(model.trails(), trails);
        let feedback = model.feedback();
        tap(&mut app, "marble_setting_feedback", mid);
        assert_eq!(model.feedback(), !feedback);
        tap(&mut app, "marble_setting_feedback_control", mid);
        assert_eq!(model.feedback(), feedback);
        tap(&mut app, "marble_setting_bpm_control", (90, 50));
        assert!(model.bpm() > 130);
        tap(&mut app, "marble_nav_scenes", mid);
        // A narrow row becomes a large card while its caption is visible.
        app.resize(240, 240);
        settle(&mut app);
        app.resize(480, 320);
        settle(&mut app);
        app.set_locale(Locale::ZhCn);
        settle(&mut app);
        app.set_locale(Locale::EnUs);
        settle(&mut app);
        app.resize(width, height);
        settle(&mut app);
        last = if last == 1 { 2 } else { 1 };
        tap(
            &mut app,
            if last == 1 {
                "marble_scene_card_1"
            } else {
                "marble_scene_card_2"
            },
            mid,
        );
        assert_eq!(model.scene(), last);
        assert_eq!(model.page(), Page::Play);
    }
}

#[test]
fn native_touch_strikes_before_lift_and_never_retriggers_on_drag_start() {
    use crate::core::model::ModelHandle;
    use crate::gallery::play::marble::MarbleSound;
    use alloc::rc::Rc;
    use core::cell::Cell;
    let mut app = fixture();
    let model = app.world.resource::<MarbleModelHandle>().unwrap().clone();
    let notes = Rc::new(Cell::new(0));
    let count = notes.clone();
    model
        .on_effect(move |_: &MarbleSound| count.set(count.get() + 1))
        .unwrap();
    model.toggle_pause();
    app.try_step().unwrap();
    let kind = PointerKind::Touch;
    let id = 1;
    let button = PointerButton::Primary;
    let x = Fixed::from_int(92);
    let y = Fixed::from_int(90);
    let down = InputEvent::PointerDown {
        kind,
        id,
        button,
        x,
        y,
    };
    let up = InputEvent::PointerUp {
        kind,
        id,
        button,
        x,
        y,
    };
    app.send_input(down.clone());
    app.try_step().unwrap();
    assert_eq!(notes.get(), 1);
    assert_eq!(model.read(MarbleModel::held_pad), Some(0));
    app.send_input(up);
    app.try_step().unwrap();
    assert_eq!(notes.get(), 1);
    assert_eq!(model.read(MarbleModel::held_pad), None);
    app.send_input(down);
    app.send_input(InputEvent::PointerMove {
        kind,
        id,
        x: x + Fixed::from_int(14),
        y,
    });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 2);
    assert_eq!(model.read(MarbleModel::held_pad), Some(0));
    app.send_input(InputEvent::PointerMove {
        kind,
        id,
        x: Fixed::from_int(388),
        y,
    });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 3);
    assert_eq!(model.read(MarbleModel::held_pad), Some(1));
    app.send_input(InputEvent::PointerCancel { kind, id, x, y });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 3);
    assert_eq!(model.read(MarbleModel::held_pad), None);

    // A complete diagonal slide can fit into a single input batch.
    let to_x = Fixed::from_int(394);
    let to_y = Fixed::from_int(223);
    app.send_input(InputEvent::PointerDown {
        kind,
        id,
        button,
        x,
        y,
    });
    app.send_input(InputEvent::PointerMove {
        kind,
        id,
        x: to_x,
        y: to_y,
    });
    app.send_input(InputEvent::PointerUp {
        kind,
        id,
        button,
        x: to_x,
        y: to_y,
    });
    app.try_step().unwrap();
    assert_eq!(notes.get(), 6);
    assert_eq!(model.read(MarbleModel::held_pad), None);
    assert_eq!(model.selected_letter(), b'E');
}
