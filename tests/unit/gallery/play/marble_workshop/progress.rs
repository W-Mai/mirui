use super::*;

#[test]
fn a_miss_spends_one_slot_and_the_line_moves_only_after_the_last_slot() {
    let mut game = stage(Theme::Candy, 9);
    let mut slot = 0;
    let turn = game.run.capacity();
    while slot < turn {
        game.phase = Phase::Return {
            start: f(169),
            time: 0,
            total: 1,
        };
        game.advance();
        slot += 1;
        if slot < turn {
            assert_eq!(game.spent, slot);
            assert_eq!(game.rooms[0].drop, Fixed::ZERO);
        }
        settle(&mut game);
    }
    assert_eq!(game.spent, 0);
    let room = &game.rooms[0];
    assert_eq!(room.drop, f(room.step.into()));
    while !game.rooms[0].crossed(game.rooms[0].step) {
        game.spent = turn - 1;
        game.phase = Phase::Return {
            start: f(128),
            time: 0,
            total: 1,
        };
        settle(&mut game);
        assert_eq!(game.page, Page::Play);
    }
    game.run.brake = 1;
    for lose in [false, true] {
        game.spent = turn - 1;
        game.phase = Phase::Return {
            start: f(81),
            time: 0,
            total: 1,
        };
        settle(&mut game);
        assert_eq!(game.run.brake, 0);
        assert_eq!(game.page, if lose { Page::Lost } else { Page::Play });
    }
    game.act(Command::Confirm);
    assert_eq!(game.page, Page::Choose);
    game.act(Command::Back);
    assert_eq!(game.page, Page::Lost);
    game.act(Command::Confirm);
    game.act(Command::Select(3));
    assert_eq!(game.run.stage, 1);
    assert_eq!(game.run.theme, Theme::Magnet);
}

#[test]
fn only_unused_marbles_can_swap_while_a_shot_is_in_flight() {
    let mut g = stage(Theme::Forge, 9);
    g.run.rack = [
        Marble::Iron,
        Marble::Volt,
        Marble::Ember,
        Marble::Plain,
        Marble::Iron,
    ];
    g.spent = 1;
    g.fire();
    let active = g.current();
    g.act(Command::Pause);
    g.act(Command::Select(1));
    assert_eq!(g.page, Page::Order);
    for slot in [0, 1] {
        assert!(!g.menu().enabled(slot));
        g.act(Command::Select(slot));
        assert_eq!(g.first, None);
    }
    g.act(Command::Select(4));
    assert_eq!(g.menu().focus, 4);
    g.act(Command::Select(2));
    assert_eq!(g.run.rack[4], Marble::Ember);
    g.act(Command::Back);
    g.act(Command::Back);
    assert_eq!(g.current(), active);
    assert_eq!(g.phase, Phase::Flying);
}

#[test]
fn upgrades_do_not_offer_a_maxed_fitting_or_a_useless_replacement() {
    let mut run = Run::new(Theme::Candy, 17, 0, false);
    assert_eq!(
        run.offers(),
        [
            Choice::Load(Marble::Ember),
            Choice::Load(Marble::Iron),
            Choice::Load(Marble::Volt)
        ]
    );
    run.rack.fill(Marble::Iron);
    run.bank = 3;
    run.spring = 3;
    run.enhanced = 1 << Marble::Iron as u8;
    for n in 9..=300 {
        run.stage = n;
        run.seed = run.next_seed();
        let offers = run.offers();
        for offer in [
            Choice::Load(Marble::Volt),
            Choice::Load(Marble::Ember),
            Choice::Brake,
        ] {
            assert!(offers.contains(&offer));
        }
    }
}

#[cfg(feature = "persistence")]
#[test]
fn a_continuous_run_reaches_the_fourth_chapter_using_only_aims_and_menu_actions() {
    // Use the same input at the cannon as a finger on the 256 square.
    // Reload every intermission to catch a repeated prize or a lost floor.
    let shots: &[(&[i32], u8)] = &[
        (&[183], 0),
        (&[4], 1),
        (&[144], 0),
        (&[104], 2),
        (&[140, 104], 2),
        (&[96, 92, 76], 0),
        (&[196, 184, 112], 0),
        (&[4, 236], 2),
        (&[16, 188, 52, 160, 128, 76], 2),
    ];
    let mut g = Workshop::new((256, 256));
    for (i, &(xs, choice)) in shots.iter().enumerate() {
        assert_eq!(g.run.stage, i as u32 + 1);
        for &x in xs {
            let y = if i == 0 { 56 } else { 64 };
            assert_eq!(g.page, Page::Play);
            g.aim(Vec2::new(
                Fixed::from_ratio(x, 256),
                Fixed::from_ratio(y, 256),
            ));
            g.release(false);
            assert_eq!(g.phase, Phase::Flying);
            settle(&mut g);
            assert!(g.shot.age < motion::MAX_FLIGHT);
        }
        assert_eq!(g.page, Page::Reward);
        g.restore(Checkpoint::decode(&g.checkpoint.0).unwrap());
        assert_eq!(g.page, Page::Reward);
        g.act(Command::Select(choice));
        if matches!(g.page, Page::Replace(_)) {
            g.act(Command::Select(0));
        }
        if (i + 1) % 3 == 0 {
            assert_eq!(g.page, Page::Next);
            g.restore(Checkpoint::decode(&g.checkpoint.0).unwrap());
            assert_eq!(g.page, Page::Next);
            if i != 8 {
                assert!(!g.menu().enabled(g.run.theme as u8));
            }
            g.act(Command::Select([1, 0, 2][i / 3]));
        }
    }
    assert_eq!(g.run.best, 9);
    assert_eq!(g.run.stage, 10);
    assert_eq!(g.run.theme, Theme::Pond);
    assert_eq!(g.run.capacity(), 5);
    assert_eq!(g.run.floors(), 3);
    assert_eq!(g.run.visited, Theme::Pond.bit());
    for marble in [Marble::Volt, Marble::Iron, Marble::Ember] {
        assert!(g.run.upgraded(marble));
    }
}

#[test]
fn the_record_reaches_the_red_line_on_the_same_turn_in_portrait_and_square() {
    for stage_number in [1, 5, 9] {
        let mut g = stage(Theme::Vinyl, stage_number);
        for size in [(240, 320), (390, 844), (256, 256), (480, 320)] {
            g.resize(size);
            let room = &mut g.rooms[usize::from(g.run.floors() - 1)];
            room.drop = Fixed::ZERO;
            for _ in 0..20 {
                let visible = room
                    .parts()
                    .iter()
                    .any(|&p| p.objective() && room.center(p, 0).y + f(p.r.into()) >= f(LIMIT));
                assert_eq!(visible, room.crossed(0), "stage {stage_number}, {size:?}");
                if visible {
                    break;
                }
                room.drop += f(room.step.into());
            }
            assert!(room.crossed(0));
        }
    }
}

#[cfg(feature = "persistence")]
#[test]
fn invalid_flags_and_impossible_checkpoint_states_are_rejected_even_with_a_valid_checksum() {
    let g = Workshop::new((256, 256));
    for (offset, value) in [
        (18, 12),
        (19, 4),
        (22, 1),
        (23, 1),
        (24, 2),
        (25, 2),
        (26, 4),
        (36, 1),
        (37, 5),
        (38, 3),
        // An inactive floor must never be applied after validation.
        (70, 1),
        (103, 1),
        (SAVE_LEN - 5, 1),
    ] {
        let mut bytes = g.checkpoint.0;
        bytes[offset] = value;
        crate::gallery::play::expeditions::finish_packet(&mut bytes, SAVE_LEN - 4);
        assert!(Checkpoint::decode(&bytes).is_none(), "{offset} accepted");
    }
}
