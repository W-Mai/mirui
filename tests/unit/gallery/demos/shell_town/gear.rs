use super::*;
use crate::gallery::play::shell_town::{Bounty, Pair};
const SHAPES: [(u16, u16); 7] = [
    (240, 240),
    (320, 240),
    (240, 320),
    (480, 320),
    (320, 480),
    (720, 405),
    (256, 256),
];

#[test]
fn the_clock_opens_a_frozen_preview_and_the_cargo_counter_returns_to_sea() {
    let mut app = board(256, 256, Locale::ZhCn);
    let root = app.spawn_root().id();
    mount(&mut app, root);
    let model = game(&mut app);
    collect(&mut app, &model);
    tap(&mut app, "town_primary");
    tick(&mut app, 251);
    assert!(model.hud().skip);
    assert_eq!(model.hud().bounty, Bounty::Open);
    tap(&mut app, "town_tide");
    let original = model.menu();
    assert_eq!(model.page(), Page::Refit);
    for lang in [Locale::ZhCn, Locale::EnUs] {
        app.set_locale(lang);
        for size in SHAPES {
            app.backend.resize(size.0, size.1);
            tick(&mut app, 2);
            // The two taps at the end of each visit return to the live
            // coast. Only time spent in a menu must be frozen.
            let time = model.hud().seconds;
            for (n, id) in ["town_card_0", "town_card_1", "town_card_2"]
                .iter()
                .enumerate()
            {
                tap(&mut app, id);
                assert_eq!(model.selection() as usize, n);
                let before = model.menu().outfit.offers;
                tap(&mut app, "town_book");
                assert_ne!(model.menu().outfit.offers.right, before.right);
                assert_eq!(model.hud().seconds, time);
            }
            tap(&mut app, "town_arcade");
            tap(&mut app, "town_context");
            fits(&app);
            assert_eq!(model.menu().trip.catch, original.trip.catch);
            target(&app, "town_secondary");
            target(&app, "town_primary");
            tap(&mut app, "town_back");
            assert_eq!(model.page(), Page::Sea);
            tap(&mut app, "town_materials");
            assert_eq!(model.page(), Page::Hold);
            tap(&mut app, "town_secondary");
            assert_eq!(model.page(), Page::Refit);
            assert_eq!(
                model.menu().outfit.offers.parts,
                original.outfit.offers.parts
            );
        }
    }
    tap(&mut app, "town_primary");
    assert_eq!(model.page(), Page::Sea);
    assert!(model.hud().high);
    assert_eq!(model.hud().bounty, Bounty::Open);
    assert_ne!(model.menu().outfit.active, [Pair::default(); 2]);
    assert!(!model.menu().outfit.rig.filled());
    assert!(model.pad().is_none());
    fits(&app);
}

#[cfg(feature = "persistence")]
fn arriving(width: u16, height: u16, locale: Locale) -> Game {
    use crate::core::storage::{MemoryStorage, Storage};
    use crate::gallery::play::shell_town::{Command, SAVE_LEN, Tool, Trigger};
    let mut g = Town::new((256, 256));
    g.page = Page::Found;
    g.home.built = 1;
    g.home.timber = 365;
    g.home.record = 3;
    g.trip.cleared = 3;
    g.trip.leg = 2;
    g.trip.catch = 9;
    g.outfit.rig.sides = [
        Pair {
            trigger: Some(Trigger::Hook),
            tool: Some(Tool::Whistle),
        },
        Pair {
            trigger: Some(Trigger::Bell),
            tool: Some(Tool::Raft),
        },
    ];
    g.outfit.rig.flags = [255, 255, 255, 255, 15];
    g.outfit.rig.displayed = 24;
    g.act(Command::Confirm);
    let mut bytes = [0; SAVE_LEN];
    g.encode_into(&mut bytes).unwrap();
    assert_eq!(CheckpointSummary::read(&bytes).unwrap().sails, 36);
    let mut app = board(width, height, locale);
    let root = app.spawn_root().id();
    let mut store = MemoryStorage::new();
    store.write("shell_town/crossing", &bytes).unwrap();
    setup_app_with_storage(&mut app, root, store.into_handle());
    app
}

#[cfg(feature = "persistence")]
#[test]
fn the_escort_and_its_wake_refresh_inside_the_arrival_picture() {
    use crate::surface::FramebufferAccess;

    for (width, height) in [(256, 256), (240, 240), (320, 240), (240, 320), (480, 320)] {
        let mut app = arriving(width, height, Locale::ZhCn);
        app.prepare_text_layout().unwrap();
        let mut partial = alloc::vec::Vec::with_capacity(width as usize * height as usize * 4);
        for frame in 0..34 {
            app.advance_clock_ns(20_000_000);
            assert!(!app.tick());
            app.render_dirty().unwrap();
            partial.clear();
            partial.extend_from_slice(app.backend.framebuffer().read_pixels().unwrap().bytes());
            app.render().unwrap();
            let display = app.backend.framebuffer();
            let image = display.read_pixels().unwrap();
            let row = partial.len() / usize::from(height);
            let delta = partial.iter().zip(image.bytes()).position(|(a, b)| a != b);
            if let Some(i) = delta {
                let x = i % row * usize::from(width) / row;
                let y = i / row;
                panic!("stale pixel at ({x},{y}) on {width}x{height}, frame {frame}");
            }
        }
    }
}

#[cfg(feature = "persistence")]
fn landing(width: u16, height: u16, locale: Locale) -> (Game, TownHandle) {
    let mut app = arriving(width, height, locale);
    let model = game(&mut app);
    assert_eq!(model.page(), Page::Landfall);
    (app, model)
}

#[cfg(feature = "persistence")]
#[test]
fn the_boat_opens_all_six_rows_and_the_chosen_sail_is_only_paid_for_on_departure() {
    for lang in [Locale::ZhCn, Locale::EnUs] {
        let (mut app, m) = landing(240, 240, lang);
        let panel = layout::layout(m.viewport()).postcard(m.menu());
        touch(
            &mut app,
            (panel.x + 23).into(),
            (panel.y + panel.height - 12).into(),
        );
        assert_eq!(m.page(), Page::Loadout);
        let rig = m.menu().outfit.rig;
        tap(&mut app, "town_secondary");
        assert_eq!(m.menu().outfit.rig.sides[0].tool, rig.sides[1].tool);
        tap(&mut app, "town_secondary");
        assert_eq!(m.menu().outfit.rig, rig);
        tap(&mut app, "town_primary");
        tap(&mut app, "town_primary");
        assert_eq!(m.page(), Page::Passage);
        tap(&mut app, "town_card_1");
        tap(&mut app, "town_back");
        tap(&mut app, "town_secondary");
        assert_eq!(m.page(), Page::Haven);
        let cash = m.menu().home.timber;
        let boat = layout::layout(m.viewport()).harbor();
        touch(
            &mut app,
            (boat.left + boat.side / 2).into(),
            (boat.top + boat.side / 2).into(),
        );
        assert_eq!(m.page(), Page::Sails);
        let slots = [
            "town_card_0",
            "town_card_1",
            "town_card_2",
            "town_book",
            "town_arcade",
            "town_retreat",
        ];
        for (i, id) in slots.iter().enumerate() {
            tap(&mut app, id);
            assert_eq!(m.selection(), i as u8);
            tap(&mut app, "town_primary");
            assert_eq!(m.page(), Page::Patterns);
            for (j, other) in slots.iter().enumerate() {
                tap(&mut app, other);
                assert_eq!(m.selection(), j as u8);
                fits(&app);
                assert_eq!(m.menu().home.timber, cash);
            }
            if i < 5 {
                tap(&mut app, "town_back");
            }
        }
        for (w, h) in SHAPES {
            app.backend.resize(w, h);
            tick(&mut app, 4);
            fits(&app);
            for id in slots {
                target(&app, id);
            }
        }
        tap(&mut app, "town_primary");
        assert_eq!(m.page(), Page::Chart);
        assert_eq!(m.menu().home.timber, cash);
        tap(&mut app, "town_primary");
        assert_eq!(m.page(), Page::Sea);
        assert_eq!(m.menu().home.timber, cash - 16);
        assert_eq!(m.menu().outfit.rig.booked, 36);
    }
}

#[test]
fn the_landing_heading_is_the_place_on_the_map_in_both_languages() {
    use crate::gallery::play::shell_town::{Port, Route};
    let mut m = Town::new((256, 256)).menu();
    for locale in [Locale::ZhCn, Locale::EnUs] {
        for (i, site) in Port::ALL.into_iter().enumerate() {
            m.page = Page::Found;
            let choice = words::card(m, i as u8).pick(locale);
            m.home.berth = site;
            m.page = Page::Landfall;
            m.trip.leg = 2;
            assert_eq!(words::title(m).pick(locale), choice);
        }
        for route in Route::ALL {
            m.trip.route = route;
            for leg in 0..2 {
                m.trip.leg = leg;
                assert_eq!(
                    words::title(m).pick(locale),
                    words::island(route).pick(locale)
                );
            }
        }
    }
}

#[test]
fn only_obstacles_and_impending_lightning_can_cover_the_steering_area() {
    use crate::gallery::play::shell_town::Notice::*;
    let mut h = Town::new((240, 240)).hud();
    for n in [
        None, Steering, Equip, High, Parry, Swipe, Reflect, NewLamp, NewMallet, Pet, Rescue,
        Vitality, Split, Cargo, Heal, Locks, Last, Moonlit, Safe,
    ] {
        h.notice = n;
        assert!(words::alert(h).is_none(), "{n:?}");
    }
    for n in [Island, Shoal, Cracked, Squall] {
        h.notice = n;
        assert!(words::alert(h).is_some(), "{n:?}");
    }
}
