use super::*;
use crate::core::i18n::Locale;
use crate::gallery::play::shell_town::{Gear, Page, TownHandle};
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::surface::framebuf::FramebufSurface;
use crate::ui::branch::is_hidden_in_tree;

type Game = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn board(width: u16, height: u16, locale: Locale) -> Game {
    let mut app = App::builder(FramebufSurface::headless(width, height))
        .manual_clock()
        .config(
            crate::app::AppConfig::default()
                .text_layout_limits(crate::text::TextLayoutLimits::EMBEDDED),
        )
        .rasterizer(SwRasterizer::BASIC)
        .build();
    app.set_locale(locale);
    app
}

#[track_caller]
fn tick(app: &mut Game, frames: usize) {
    for _ in 0..frames {
        if let Err(err) = app.advance_clock_ns(40_000_000).try_step() {
            panic!(
                "{err:?} on {:?}, text failure {:?}",
                app.backend.viewport().logical_size(),
                app.last_text_layout_failure()
            );
        }
    }
}

fn game(app: &mut Game) -> TownHandle {
    app.prepare_text_layout()
        .expect("embedded text reservation");
    tick(app, 2);
    let root = app.find_by_id("shell_town").unwrap();
    app.world.get::<scene::Scene>(root).unwrap().model.clone()
}

#[track_caller]
fn fits(app: &Game) {
    for label in crate::gallery::demos::text_fits(&app.world) {
        assert!(
            !label.overflows(1),
            "{:?}: {label:?}",
            app.backend.viewport().logical_size()
        );
    }
}

#[track_caller]
fn target(app: &Game, id: &str) -> Rect {
    let entity = app.find_by_id(id).unwrap();
    assert!(!is_hidden_in_tree(&app.world, entity), "{id}");
    let (w, h) = app.backend.viewport().logical_size();
    let r = app.rect_of(entity).unwrap();
    assert!(
        r.w >= 40
            && r.h >= 40
            && r.x >= 0
            && r.y >= 0
            && r.x + r.w <= i32::from(w)
            && r.y + r.h <= i32::from(h),
        "{id} at {w}x{h}: {r:?}"
    );
    r
}

#[track_caller]
fn check_header(app: &Game, title: &str, trailing: &str) {
    let left = target(app, "town_back");
    let right = target(app, trailing);
    let (w, _) = app.backend.viewport().logical_size();
    let width = Fixed::from_int(i32::from(w));
    assert_eq!((left.w, left.h, left.y), (right.w, right.h, right.y));
    assert_eq!(left.x, width - right.x - right.w);
    assert!(left.x >= 4);
    let name = crate::gallery::demos::text_fits(&app.world)
        .into_iter()
        .find(|fit| fit.text == title)
        .expect("a visible heading")
        .lines;
    assert!(
        (name.x + name.w / 2 - width / 2).abs() <= 1,
        "{title}: {name:?}"
    );
    assert!((name.y + name.h / 2 - left.y - left.h / 2).abs() <= 1);
}

fn touch(app: &mut Game, x: Fixed, y: Fixed) {
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    app.send_input(InputEvent::PointerDown {
        kind,
        button,
        id: 1,
        x,
        y,
    });
    app.send_input(InputEvent::PointerUp {
        kind,
        button,
        id: 1,
        x,
        y,
    });
    tick(app, 2);
}

#[track_caller]
fn tap(app: &mut Game, id: &str) {
    fits(app);
    let r = target(app, id);
    touch(app, r.x + r.w / 2, r.y + r.h / 2);
}

fn collect(app: &mut Game, model: &TownHandle) {
    fits(app);
    touch(app, 191.into(), 183.into());
    tick(app, 30);
    assert_eq!(model.page(), Page::Forge);
    assert_eq!(model.hud().timber, 20);
}

#[test]
fn a_real_touch_crossing_keeps_the_selected_sail_through_rotation_and_language_changes() {
    let mut app = board(256, 256, Locale::ZhCn);
    let root = app.spawn_root().id();
    mount(&mut app, root);
    let model = game(&mut app);
    collect(&mut app, &model);
    for locale in [Locale::ZhCn, Locale::EnUs] {
        app.set_locale(locale);
        for size in [(240, 240), (320, 240), (480, 320), (240, 320), (256, 256)] {
            app.backend.resize(size.0, size.1);
            tick(&mut app, 3);
            assert_eq!(model.viewport(), size);
            for (index, id) in ["town_card_0", "town_card_1", "town_card_2"]
                .into_iter()
                .enumerate()
            {
                tap(&mut app, id);
                assert_eq!(model.selection(), index as u8);
                assert_eq!(model.hud().timber, 20);
            }
            target(&app, "town_primary");
            target(&app, "town_back");
            fits(&app);
        }
    }
    tap(&mut app, "town_primary");
    assert!(model.menu().home.has(Gear::Sail));
    assert_eq!(model.hud().timber, 0);
    tap(&mut app, "town_pause");
    let time = model.hud().seconds;
    tap(&mut app, "town_book");
    for i in 0..crate::gallery::play::shell_town::GUIDE_PAGES {
        assert_eq!(model.page(), Page::Guide);
        assert_eq!(model.selection(), i);
        fits(&app);
        tap(&mut app, "town_primary");
    }
    assert_eq!(model.hud().seconds, time);
    tap(&mut app, "town_retreat");
    tap(&mut app, "town_primary");
    tap(&mut app, "town_primary");
    assert_eq!(model.page(), Page::Haven);
    tap(&mut app, "town_primary");
    for i in 0..3 {
        let island = layout::layout(model.viewport()).chart(i);
        assert!(island.side >= 40);
        touch(
            &mut app,
            (island.left + island.side / 2).into(),
            (island.top + island.side / 2).into(),
        );
        assert_eq!(model.selection(), i as u8);
    }
    tap(&mut app, "town_primary");
    assert_eq!(model.page(), Page::Sea);
    assert!(model.menu().home.has(Gear::Sail));
}

#[cfg(feature = "persistence")]
#[test]
fn a_touch_install_writes_one_checkpoint_after_releasing_the_model() {
    use crate::core::storage::{MemoryStorage, Storage};
    const KEY: &str = "shell_town/crossing";
    let store = MemoryStorage::new().into_shared();
    let mut app = board(256, 256, Locale::ZhCn);
    let root = app.spawn_root().id();
    setup_app_with_storage(&mut app, root, store.clone().into_handle());
    let model = game(&mut app);
    collect(&mut app, &model);
    tap(&mut app, "town_card_1");
    assert!(store.read(KEY).unwrap().is_none());
    tap(&mut app, "town_primary");
    let saved = store.read(KEY).unwrap().expect("installation checkpoint");
    touch(&mut app, 100.into(), 99.into());
    tick(&mut app, 25);
    assert_eq!(store.read(KEY).unwrap(), Some(saved));
    drop(app);
    let mut app = board(320, 240, Locale::EnUs);
    let root = app.spawn_root().id();
    setup_app_with_storage(&mut app, root, store.into_handle());
    let restored = game(&mut app);
    assert!(restored.menu().home.has(Gear::Net));
    assert_eq!(restored.hud().timber, 0);
    assert_eq!(restored.page(), Page::Sea);
    assert_eq!(restored.viewport(), (320, 240));
    assert_eq!(restored.hud().seconds, 45);
}

#[test]
fn a_live_tide_reuses_the_rgb565_strip_and_touch_storage() {
    use crate::render::texture::ColorFormat;
    use crate::surface::band::BandSurface;
    use crate::test_support::tracked_allocations;
    use core::cell::Cell;
    let sent = Cell::new(0usize);
    let mut strip = [0; 256 * 16 * 2];
    let panel = BandSurface::single(
        &mut strip[..],
        256,
        256,
        ColorFormat::RGB565Swapped,
        |bytes, _| sent.set(sent.get() + bytes.len()),
    )
    .build()
    .unwrap();
    let mut app = App::builder(panel)
        .config(crate::app::AppConfig::mcu_standard())
        .manual_clock()
        .rasterizer(SwRasterizer::BASIC)
        .build();
    let root = app.spawn_root().id();
    mount(&mut app, root);
    app.prepare_text_layout()
        .expect("embedded text reservation");
    let mut steer = |f| {
        if f % 12 == 2 {
            let x = Fixed::from_int(if f % 24 == 2 { 54 } else { 111 });
            let y = Fixed::from_int(133);
            let kind = PointerKind::Touch;
            let button = PointerButton::Primary;
            app.send_input(InputEvent::PointerDown {
                kind,
                button,
                id: 1,
                x,
                y,
            });
            app.send_input(InputEvent::PointerUp {
                kind,
                button,
                id: 1,
                x,
                y,
            });
        }
        app.advance_clock_ns(20_000_000).try_step().unwrap();
    };
    for f in 0..60 {
        steer(f)
    }
    sent.set(0);
    let allocations = tracked_allocations(|| {
        for f in 60..132 {
            steer(f)
        }
    });
    assert!(sent.get() > 0);
    assert_eq!(allocations, 0);
}

#[cfg(feature = "persistence")]
#[test]
fn a_busy_port_and_rare_plans_fit_the_smallest_screen() {
    use crate::core::storage::{MemoryStorage, Storage};
    use crate::gallery::play::shell_town::{Command, SAVE_LEN};
    let mut history = Town::new((480, 320));
    history.page = Page::Found;
    history.home.record = u32::MAX;
    history.home.timber = u16::MAX;
    history.home.rescues = u16::MAX;
    history.home.ports = [1051, 2073, 65100];
    history.home.salvage = u16::MAX;
    history.home.plans = 31;
    history.trip.leg = 2;
    history.trip.cleared = u32::MAX;
    history.trip.catch = u16::MAX;
    history.act(Command::Confirm);
    let mut saved = [0; SAVE_LEN];
    history.encode_into(&mut saved).unwrap();

    for (w, h, locale) in [
        (240, 240, Locale::ZhCn),
        (240, 240, Locale::EnUs),
        (320, 240, Locale::EnUs),
        (310, 310, Locale::ZhCn),
    ] {
        let mut app = board(w, h, locale);
        let root = app.spawn_root().id();
        let mut store = MemoryStorage::new();
        store.write("shell_town/crossing", &saved).unwrap();
        setup_app_with_storage(&mut app, root, store.into_handle());
        let model = game(&mut app);
        assert_eq!(model.page(), Page::Landfall);
        tap(&mut app, "town_secondary");
        assert_eq!(model.page(), Page::Haven);
        tap(&mut app, "town_fleet");
        tap(&mut app, "town_card_1");
        tap(&mut app, "town_primary");
        tap(&mut app, "town_shop");
        tap(&mut app, "town_secondary");
        tap(&mut app, "town_card_0");
        tap(&mut app, "town_primary");
        assert!(model.menu().home.has(Gear::Lamp));
        tap(&mut app, "town_back");
        tap(&mut app, "town_secondary");
        tap(&mut app, "town_primary");
        tap(&mut app, "town_primary");
        tap(&mut app, "town_pause");
        fits(&app);
    }
}

#[test]
fn anchors_leave_space_for_all_three_islands_and_the_bottom_bar() {
    use super::layout::layout;
    for w in [
        240, 256, 279, 280, 310, 320, 355, 375, 390, 480, 560, 640, 844, 1024,
    ] {
        for h in [240, 256, 280, 320, 355, 390, 439, 480, 560, 844] {
            let l = layout((w, h));
            for i in 0..3 {
                let a = l.chart(i);
                assert!(a.left >= 0 && a.top >= l.top && a.side >= 48 && a.left + a.side <= l.w);
                assert!(
                    a.top + a.side <= l.h - l.line() - l.key - l.margin(),
                    "{w}x{h} {i} {a:?}"
                );
                for j in 0..i {
                    let b = l.chart(j);
                    assert!(
                        (a.left - b.left).abs() >= a.side || (a.top - b.top).abs() >= a.side,
                        "islands {i} and {j} overlap on {w}x{h}: {a:?}, {b:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn idle_poses_are_identical_when_repainted_between_animation_steps() {
    let mut app = board(256, 256, Locale::ZhCn);
    let root = app.spawn_root().id();
    mount(&mut app, root);
    let model = game(&mut app);
    for id in ["town_materials", "town_card_1", "town_back"] {
        tap(&mut app, id);
        for step in 0..23 {
            app.advance_clock_ns(16_000_000).try_step().unwrap();
            let before = app.backend.pixels().to_vec();
            app.render().unwrap();
            assert!(
                app.backend.pixels() == before,
                "{} at {step} on {:?}",
                id,
                model.page()
            );
        }
    }
}

#[test]
fn a_rescue_outside_the_frame_has_one_bearing_below_the_counters() {
    use crate::gallery::play::shell_town::Prize;
    let mut g = Town::new((256, 256));
    g.awake = true;
    g.home.built = 1;
    let mut sailor = g.sea.loot[0].unwrap();
    sailor.kind = Prize::Sailor;
    sailor.pos = g.sea.player.pos;
    g.sea.loot[0] = Some(sailor);
    assert!(shoreline::distress(&g).is_none());
    sailor.pos.x = Fixed::from_int(-3);
    g.sea.loot[0] = Some(sailor);
    let (x, y, dx, dy) = shoreline::distress(&g).unwrap();
    assert_eq!((dx, dy), (-1, 0));
    assert!((18..=19).contains(&x));
    assert!((47..=192).contains(&y));
    g.sea.high = true;
    assert!(shoreline::distress(&g).is_none());
}

#[test]
fn bearings_move_along_the_edge_clear_of_the_thumb_and_pause_after_a_rescue() {
    use crate::gallery::play::plane::Vec2;
    use crate::gallery::play::shell_town::{Notice, Prize};
    for (x, y) in [(-6, 140), (265, 140), (112, 5), (112, 270)] {
        let mut g = Town::new((256, 256));
        g.awake = true;
        g.home.built = 1;
        let mut boat = g.sea.loot[0].unwrap();
        boat.kind = Prize::Sailor;
        boat.pos = Vec2::new(x.into(), y.into());
        g.sea.loot[0] = Some(boat);
        let (u, v, dx, dy) = shoreline::distress(&g).unwrap();
        let pad = Vec2::new(u.into(), v.into());
        g.touch(pad, pad);
        let (a, b, i, j) = shoreline::distress(&g).unwrap();
        assert_eq!((dx, dy), (i, j));
        assert!((a - u).abs().max((b - v).abs()) >= 48);
        assert!((18..=238).contains(&a) && (47..=192).contains(&b));
        g.notice = Notice::Safe;
        assert!(shoreline::distress(&g).is_none());
    }
}

#[cfg(feature = "persistence")]
#[test]
fn a_second_tap_after_healing_cannot_turn_into_a_dock_or_departure() {
    use crate::core::storage::{MemoryStorage, Storage};
    use crate::gallery::play::shell_town::{PERIOD, SAVE_LEN};

    let mut last = Town::new((240, 240));
    last.awake = true;
    last.trip.hearts = 2;
    last.sea.high = true;
    last.sea.elapsed = PERIOD - 1;
    last.advance_ms(20);
    assert_eq!(last.page, Page::Landfall);
    let mut saved = [0; SAVE_LEN];
    last.encode_into(&mut saved).unwrap();

    for locale in [Locale::EnUs, Locale::ZhCn] {
        let mut app = board(240, 240, locale);
        let root = app.spawn_root().id();
        let mut store = MemoryStorage::new();
        store.write("shell_town/crossing", &saved).unwrap();
        setup_app_with_storage(&mut app, root, store.into_handle());
        let model = game(&mut app);
        tick(&mut app, 2);
        let key = target(&app, "town_rest");
        let next = target(&app, "town_primary");
        let dock = target(&app, "town_secondary");
        tap(&mut app, "town_rest");
        let after = model.hud().timber;
        assert_eq!(model.menu().trip.hearts, 3);
        assert_eq!(target(&app, "town_primary"), next);
        assert_eq!(target(&app, "town_secondary"), dock);
        assert_eq!(target(&app, "town_rest"), key);
        touch(
            &mut app,
            key.x + key.w / 2 - Fixed::from_int(3),
            key.y + key.h / 2,
        );
        assert_eq!(model.page(), Page::Landfall);
        assert_eq!(model.hud().timber, after);
        fits(&app);
    }
}

mod gear;
mod pier;

#[cfg(feature = "persistence")]
#[test]
fn support_rates_follow_the_selected_card_and_maxing_out_does_not_move_the_buttons() {
    use crate::core::storage::{MemoryStorage, Storage};
    use crate::gallery::play::shell_town::{Command, Port, SAVE_LEN};
    let mut history = Town::new((256, 256));
    history.page = Page::Haven;
    history.home.timber = 1000;
    for port in Port::ALL {
        history.home.found(port);
    }
    history.act(Command::Fleet);
    history.act(Command::Confirm);
    let mut saved = [0; SAVE_LEN];
    history.encode_into(&mut saved).unwrap();
    for size in [(240, 240), (320, 240), (336, 280), (426, 355), (480, 320)] {
        let mut app = board(size.0, size.1, Locale::ZhCn);
        let root = app.spawn_root().id();
        let mut store = MemoryStorage::new();
        store.write("shell_town/crossing", &saved).unwrap();
        setup_app_with_storage(&mut app, root, store.into_handle());
        let model = game(&mut app);
        assert_eq!(model.page(), Page::Haven);
        tap(&mut app, "town_fleet");
        for (i, id, rates) in [
            (0, "town_card_0", ["8", "10", "12", "14"]),
            (1, "town_card_1", ["1.06", "0.98", "0.90", "0.82"]),
            (2, "town_card_2", ["0.46", "0.50", "0.54", "0.58"]),
        ] {
            tap(&mut app, id);
            let button = target(&app, "town_secondary");
            for (rank, value) in rates.iter().enumerate() {
                for locale in [Locale::ZhCn, Locale::EnUs] {
                    app.set_locale(locale);
                    tick(&mut app, 2);
                    fits(&app);
                    check_header(
                        &app,
                        words::title(model.menu()).pick(locale),
                        "town_materials",
                    );
                    let entity = app.find_by_id("town_description").unwrap();
                    let caption = crate::gallery::demos::text_fits(&app.world)
                        .into_iter()
                        .find(|s| s.entity == entity)
                        .unwrap()
                        .text;
                    assert!(caption.contains(value), "{caption}");
                    if let Some(next) = rates.get(rank + 1) {
                        assert!(caption.contains("→") && caption.contains(next), "{caption}");
                    } else {
                        assert!(!caption.contains("→"), "{caption}");
                    }
                    assert_eq!(target(&app, "town_secondary"), button);
                }
                tap(&mut app, "town_secondary");
                assert_eq!(model.page(), Page::Fleet);
                assert_eq!(model.menu().home.rank[i], ((rank + 1) as u8).min(3));
                assert_eq!(model.menu().home.partner, Port::Beacon);
            }
        }
        assert_eq!(model.menu().home.timber, 70);
        tap(&mut app, "town_card_1");
        tap(&mut app, "town_primary");
        assert_eq!(model.menu().home.partner, Port::Mill);
    }
}
