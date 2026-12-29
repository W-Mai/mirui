use super::*;
use crate::gallery::play::shell_town::{Board, Cast, Command, Game as Attraction, Meter};
use crate::test_support::tracked_allocations;

fn enter() -> (Game, TownHandle) {
    let mut app = board(256, 256, Locale::ZhCn);
    let root = app.spawn_root().id();
    mount(&mut app, root);
    let model = game(&mut app);
    tap(&mut app, "town_secondary");
    assert_eq!(model.page(), Page::Pier);
    (app, model)
}

#[test]
fn pier_attractions_share_their_draw_and_touch_coordinates_in_both_languages() {
    let (mut app, model) = enter();
    for (size, locale) in [
        ((240, 240), Locale::EnUs),
        ((256, 256), Locale::ZhCn),
        ((320, 240), Locale::EnUs),
        ((240, 320), Locale::ZhCn),
        ((480, 320), Locale::EnUs),
        ((390, 844), Locale::ZhCn),
        ((844, 390), Locale::EnUs),
        ((336, 280), Locale::EnUs),
        ((426, 355), Locale::EnUs),
        ((528, 440), Locale::EnUs),
        ((672, 560), Locale::EnUs),
        ((768, 640), Locale::EnUs),
    ] {
        app.backend.resize(size.0, size.1);
        app.set_locale(locale);
        tick(&mut app, 3);
        let plan = layout::layout(size);
        assert_eq!(model.viewport(), size);
        check_header(
            &app,
            words::title(model.menu()).pick(locale),
            "town_context",
        );
        for (i, id) in ["town_card_0", "town_card_1", "town_card_2"]
            .into_iter()
            .enumerate()
        {
            tap(&mut app, id);
            assert_eq!(model.menu().game, Attraction::ALL[i]);
            let cell = target(&app, id);
            // text_fits reports the line centered on the outer rect. The
            // native label is centered inside its padding, below the sprite.
            let entity = app.find_by_id(id).unwrap();
            let padding = app
                .world
                .get::<crate::ui::Style>(entity)
                .unwrap()
                .layout
                .padding;
            let top = padding.top.resolve(cell.h).unwrap();
            let bottom = padding.bottom.resolve(cell.h).unwrap();
            let line = crate::gallery::demos::text_fits(&app.world)
                .into_iter()
                .find(|fit| fit.entity == entity)
                .expect("visible game title");
            assert_eq!(line.text, words::card(model.menu(), i as u8).pick(locale));
            let mid = line.lines.y + (line.lines.h + top - bottom) / 2;
            let center = cell.y + cell.h - Fixed::from_int(plan.line() + 6) / 2;
            assert!(
                (mid - center).abs() <= 1,
                "{id} at {size:?}: {mid:?} in {cell:?}"
            );
            let launch = target(&app, "town_primary");
            let left = target(&app, "town_card_0");
            let right = target(&app, "town_card_2");
            assert!((left.x - launch.x).abs() <= 1);
            assert!((right.x + right.w - launch.x - launch.w).abs() <= 1);
            let words::Label::Words(label) = words::action(model.menu(), Command::Confirm) else {
                panic!("missing pier action")
            };
            let text = crate::gallery::demos::text_fits(&app.world)
                .into_iter()
                .find(|s| s.text == label.pick(locale))
                .expect("visible pier action")
                .lines;
            let arrow = text.x - Fixed::from_int(plan.mark() + plan.gap);
            let clearance = Fixed::from_int(plan.launch_trim(launch.w.round().to_int()) + plan.gap);
            assert!(
                arrow >= launch.x + clearance,
                "{label} at {size:?}: {text:?}"
            );
            assert!(
                text.x + text.w <= launch.x + launch.w - clearance,
                "{label} at {size:?}: {text:?}"
            );
            tap(&mut app, "town_primary");
            assert_eq!(model.page(), Page::Pastime);
            target(&app, "town_context");
            match i {
                0 => {
                    let grid = plan.grid(5);
                    let (x, y) = grid.center(24);
                    touch(&mut app, x.into(), y.into());
                    assert_eq!(
                        model.sample(|g| match &g.pier.board {
                            Board::Shells(m) => m.picked,
                            _ => None,
                        }),
                        Some(24)
                    );
                    fits(&app);
                    tap(&mut app, "town_context");
                    assert!(model.sample(|g| g.pier.hinting()));
                }
                1 => {
                    for spot in [1, 2, 0] {
                        let b = plan.fishing_spot(spot);
                        assert!(b.side >= 40);
                        touch(
                            &mut app,
                            (b.left + b.side / 2).into(),
                            (b.top + b.side / 2).into(),
                        );
                        assert_eq!(model.menu().spot, spot as u8);
                        assert!(matches!(model.meter(), Meter::Rod(Cast::Ready, false, ..)));
                    }
                    touch(&mut app, (plan.w / 2).into(), (plan.h / 2).into());
                    assert!(matches!(
                        model.meter(),
                        Meter::Rod(Cast::Waiting, false, ..)
                    ));
                }
                _ => {
                    let pick = model.sample(|g| match &g.pier.board {
                        Board::Lights(b) => b.suggested,
                        _ => panic!(),
                    });
                    let (x, y) = plan.grid(4).center(pick);
                    touch(&mut app, x.into(), y.into());
                    assert!(matches!(model.meter(), Meter::Lights(_, _, 1)));
                }
            }
            tap(&mut app, "town_back");
            if model.page() == Page::Prize {
                tap(&mut app, "town_secondary");
            }
            assert_eq!(model.page(), Page::Pier);
        }
        tap(&mut app, "town_context");
        let (x, y) = plan.grid(3).center(8);
        touch(&mut app, x.into(), y.into());
        assert_eq!(model.selection(), 8);
        tap(&mut app, "town_back");
    }
    tap(&mut app, "town_back");
    assert_eq!(model.page(), Page::Sea);
    assert!(model.hud().docked);
}

#[test]
fn swipe_spends_exactly_one_turn_and_keeps_the_new_board_on_rotation() {
    let (mut app, model) = enter();
    tap(&mut app, "town_primary");
    let [a, b] = model.sample(|g| match &g.pier.board {
        Board::Shells(m) => m.suggestion,
        _ => panic!(),
    });
    let grid = layout::layout(model.viewport()).grid(5);
    let (x, y) = grid.center(a);
    let (xx, yy) = grid.center(b);
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    app.send_input(InputEvent::PointerDown {
        kind,
        button,
        id: 1,
        x: x.into(),
        y: y.into(),
    });
    tick(&mut app, 1);
    for n in 1..=4 {
        app.send_input(InputEvent::PointerMove {
            kind,
            id: 1,
            x: (x + (xx - x) * n / 4).into(),
            y: (y + (yy - y) * n / 4).into(),
        });
        tick(&mut app, 1);
    }
    tick(&mut app, 100);
    app.send_input(InputEvent::PointerMove {
        kind,
        id: 1,
        x: 158.into(),
        y: 206.into(),
    });
    app.send_input(InputEvent::PointerUp {
        kind,
        button,
        id: 1,
        x: 158.into(),
        y: 206.into(),
    });
    tick(&mut app, 10);
    let saved = model.meter();
    assert!(matches!(saved, Meter::Order(3.., _, 7, _)), "{saved:?}");
    app.backend.resize(320, 240);
    tick(&mut app, 3);
    assert_eq!(model.meter(), saved);
    assert_eq!(tracked_allocations(|| tick(&mut app, 32)), 0);
}

#[test]
fn angling_cancellation_releases_the_spool_and_keeps_the_bite_live() {
    let (mut app, model) = enter();
    tap(&mut app, "town_card_1");
    tap(&mut app, "town_primary");
    touch(&mut app, 124.into(), 152.into());
    for _ in 0..70 {
        if matches!(model.meter(), Meter::Rod(Cast::Bite, ..)) {
            break;
        }
        tick(&mut app, 1);
    }
    let kind = PointerKind::Touch;
    let button = PointerButton::Primary;
    app.send_input(InputEvent::PointerDown {
        kind,
        button,
        id: 1,
        x: 72.into(),
        y: 116.into(),
    });
    tick(&mut app, 6);
    assert!(matches!(model.meter(), Meter::Rod(Cast::Reeling, true, ..)));
    app.send_input(InputEvent::PointerCancel {
        kind,
        id: 1,
        x: 72.into(),
        y: 116.into(),
    });
    tick(&mut app, 2);
    assert!(matches!(
        model.meter(),
        Meter::Rod(Cast::Reeling, false, ..)
    ));
    assert_eq!(tracked_allocations(|| tick(&mut app, 8)), 0);
    model.act(Command::Back);
    tick(&mut app, 2);
    assert_eq!(model.page(), Page::Pier);
}

#[test]
fn a_new_voyage_can_browse_the_log_without_opening_a_locked_route() {
    use crate::gallery::play::shell_town::Route;
    let mut app = board(256, 256, Locale::ZhCn);
    let root = app.spawn_root().id();
    mount(&mut app, root);
    let model = game(&mut app);
    collect(&mut app, &model);
    tap(&mut app, "town_primary");
    tap(&mut app, "town_pause");
    tap(&mut app, "town_retreat");
    tap(&mut app, "town_primary");
    tap(&mut app, "town_primary");
    tap(&mut app, "town_primary");
    assert_eq!(model.page(), Page::Chart);
    tap(&mut app, "town_context");
    assert_eq!(model.page(), Page::Atlas);
    for (w, h) in [
        (240, 240),
        (256, 256),
        (320, 240),
        (240, 320),
        (480, 320),
        (390, 844),
        (844, 390),
    ] {
        app.backend.resize(w, h);
        for locale in [Locale::EnUs, Locale::ZhCn] {
            app.set_locale(locale);
            tick(&mut app, 3);
            for i in 0..8 {
                let b = layout::layout((w, h)).atlas(i);
                assert!(b.width >= 40 && b.height >= 40);
                touch(
                    &mut app,
                    (b.x + b.width / 2).into(),
                    (b.y + b.height / 2).into(),
                );
                assert_eq!(model.selection(), i as u8);
                fits(&app);
            }
        }
    }
    tap(&mut app, "town_primary");
    assert_eq!(model.page(), Page::Atlas);
    let b = layout::layout(model.viewport()).atlas(0);
    touch(
        &mut app,
        (b.x + b.width / 2).into(),
        (b.y + b.height / 2).into(),
    );
    tap(&mut app, "town_primary");
    assert_eq!(model.page(), Page::Sea);
    assert_eq!(model.menu().trip.route, Route::Shoal);
    for locale in [Locale::ZhCn, Locale::EnUs] {
        app.backend.resize(240, 240);
        app.set_locale(locale);
        tick(&mut app, 3);
        for _ in 0..4 {
            let order = model.hud().order;
            assert!(order.job.is_some());
            tap(&mut app, "town_primary");
            assert_ne!(model.hud().order, order);
        }
    }
    tap(&mut app, "town_pause");
    tap(&mut app, "town_arcade");
    tap(&mut app, "town_back");
    tap(&mut app, "town_primary");
    assert!(model.hud().docked);
}

#[test]
fn the_opening_tip_teaches_without_starting_a_crossing() {
    let (mut app, model) = enter();
    tap(&mut app, "town_back");
    let before = model.hud();
    tap(&mut app, "town_primary");
    for _ in 0..crate::gallery::play::shell_town::GUIDE_PAGES {
        assert_eq!(model.page(), Page::Guide);
        tick(&mut app, 22);
        fits(&app);
        tap(&mut app, "town_primary");
    }
    assert_eq!(model.page(), Page::Sea);
    assert_eq!(model.hud(), before);
    collect(&mut app, &model);
}

#[cfg(feature = "persistence")]
#[test]
fn save_preview_reads_only_the_last_valid_crossing_and_never_needs_a_framebuffer() {
    use crate::gallery::play::shell_town::SAVE_LEN;
    let mut game = Town::new((256, 256));
    game.page = Page::Found;
    game.trip.leg = 2;
    game.home.record = 6;
    game.home.ports = [2, 3, 0];
    game.ledger.stamps = 0x1010_1111;
    game.ledger.stars = [3, 3, 2];
    game.ledger.wins = [2, 2, 7];
    game.ledger.best = 41;
    game.ledger.fish[0] = 17;
    game.ledger.fish[8] = 109;
    game.act(Command::Confirm);
    let mut buffer = [0; SAVE_LEN];
    game.encode_into(&mut buffer).unwrap();
    let info = CheckpointSummary {
        best: 6,
        ports: 6,
        species: 2,
        seals: 6,
        market_record: 41,
        ships: 7,
        sails: 0,
    };
    assert_eq!(
        tracked_allocations(|| assert_eq!(CheckpointSummary::read(&buffer), Some(info))),
        0
    );
    for i in 0..SAVE_LEN {
        assert_eq!(CheckpointSummary::read(&buffer[..i]), None);
        let mut bad = buffer;
        bad[i] ^= 1;
        assert_eq!(CheckpointSummary::read(&bad), None);
    }
}

#[cfg(feature = "persistence")]
#[test]
fn each_catch_and_its_training_option_fit_and_repeat_taps_never_depart() {
    use crate::core::storage::{MemoryStorage, Storage};
    use crate::gallery::play::shell_town::{Companion, SAVE_LEN, TRAIN_COST};
    for (index, buddy) in Companion::ALL.into_iter().enumerate() {
        let mut g = Town::new((240, 240));
        g.home.timber = 200;
        g.home.record = 3;
        g.trip.cleared = 3;
        g.trip.leg = 2;
        g.ledger.buddy = Some(buddy);
        g.ledger.fish = [125; 9];
        g.ledger.wins[1] = 9;
        g.ledger.stars[1] = 3;
        g.page = Page::Found;
        g.act(Command::Confirm);
        let mut buf = [0; SAVE_LEN];
        g.encode_into(&mut buf).unwrap();
        let mut app = board(240, 240, Locale::EnUs);
        let root = app.spawn_root().id();
        let mut store = MemoryStorage::new();
        store.write("shell_town/crossing", &buf).unwrap();
        setup_app_with_storage(&mut app, root, store.into_handle());
        let model = game(&mut app);
        for locale in [Locale::EnUs, Locale::ZhCn] {
            app.set_locale(locale);
            tick(&mut app, 2);
            fits(&app);
            let button = target(&app, "town_rest");
            tap(&mut app, "town_rest");
            assert_eq!(target(&app, "town_rest"), button);
            assert_eq!(model.page(), Page::Landfall);
            assert_eq!(model.menu().ledger.trained, 1 << index);
            assert_eq!(model.menu().home.timber, 200 - TRAIN_COST);
            fits(&app);
        }
        tap(&mut app, "town_secondary");
        assert_eq!(model.page(), Page::Haven);
        model.act(Command::Pier);
        model.act(Command::Journal);
        tick(&mut app, 2);
        let at = layout::layout((240, 240)).grid(3).center(index as u8);
        touch(&mut app, at.0.into(), at.1.into());
        for locale in [Locale::EnUs, Locale::ZhCn] {
            app.set_locale(locale);
            tick(&mut app, 2);
            fits(&app);
            tap(&mut app, "town_context");
            assert_eq!(model.menu().ledger.buddy, None);
            tap(&mut app, "town_context");
            assert_eq!(model.menu().ledger.buddy, Some(buddy));
            fits(&app);
        }
    }
}

#[test]
fn a_hidden_host_stops_the_tide_and_releases_the_fishing_line() {
    let (mut app, model) = enter();
    tap(&mut app, "town_card_1");
    tap(&mut app, "town_primary");
    model.reel(true);
    tick(&mut app, 2);
    app.send_input(InputEvent::HostFocus { focused: false });
    tick(&mut app, 2);
    assert!(matches!(model.meter(), Meter::Rod(_, false, ..)));
    app.send_input(InputEvent::HostVisibility { visible: false });
    tick(&mut app, 2);
    let before = model.sample(|g| g.pier.time);
    tick(&mut app, 10);
    assert_eq!(model.sample(|g| g.pier.time), before);
    app.send_input(InputEvent::HostVisibility { visible: true });
    tick(&mut app, 6);
    assert!(model.sample(|g| g.pier.time) > before);
}
