use super::*;
use crate::gallery::play::shell_town::pier::Stream;

fn visit(town: &mut Town, game: Game) {
    if town.page != Page::Pier {
        town.act(Command::Pier);
    }
    assert_eq!(town.page, Page::Pier);
    town.act(Command::Select(game as u8));
    town.act(Command::Confirm);
    assert_eq!(town.page, Page::Pastime);
}

fn solve(g: &mut Town) {
    for _ in 0..16 {
        let Board::Lights(b) = &g.pier.board else {
            panic!()
        };
        if b.solved {
            break;
        }
        let target = b.suggested;
        assert!(b.beam.lit & b.glass & (1 << target) != 0);
        g.point_at(target);
        advance(g, 8);
    }
    advance(g, 35);
    assert_eq!(g.page, Page::Prize);
    assert_eq!(g.pier.receipt.game, Game::Beacon);
}

#[test]
fn marketed_swaps_refund_a_miss_and_all_settled_boards_have_a_real_move() {
    for seed in 0..256 {
        let mut m = Market::new(seed, seed as u16);
        for left in (1..=8).rev() {
            assert_eq!(m.phase, Phase::Waiting);
            assert_eq!(m.left, left);
            let [a, b] = m.suggestion;
            assert_ne!(m.tiles[a as usize], m.tiles[b as usize]);
            assert!(market::adjacent(a, b));
            let score = m.score;
            m.choose(a);
            m.choose(b);
            assert_eq!(m.phase, Phase::Swap);
            for _ in 0..350 {
                m.tick();
                if matches!(m.phase, Phase::Waiting | Phase::Done) {
                    break;
                }
            }
            assert!(m.score >= score + 3);
        }
        assert_eq!(m.phase, Phase::Done);
    }
    let mut m = Market::new(3, 1);
    m.tiles = core::array::from_fn(|i| ((i % 5 + i / 5) % 5) as u8);
    let before = m.tiles;
    m.choose(0);
    m.choose(1);
    for _ in 0..20 {
        m.tick();
    }
    assert_eq!(m.tiles, before);
    assert_eq!((m.phase, m.left, m.score), (Phase::Waiting, 8, 0));
    m.choose(4);
    m.choose(5);
    assert_eq!(m.picked, Some(5));
}

#[test]
fn five_shells_clear_every_matching_colour_and_fall_by_column() {
    let mut m = Market::new(1, 0);
    m.tiles = [
        0, 0, 1, 0, 0, 2, 1, 0, 3, 2, 3, 4, 2, 3, 4, 1, 2, 3, 4, 0, 2, 3, 4, 0, 1,
    ];
    m.choose(2);
    m.choose(7);
    for _ in 0..7 {
        m.tick();
    }
    assert_eq!(m.phase, Phase::Burst);
    assert_eq!(m.score, 7);
    assert_eq!(m.sweep.count_ones(), 7);
    for _ in 0..13 {
        m.tick();
    }
    assert_eq!(m.offsets[13], 1);
    assert_eq!(m.offsets[8], 2);
    assert_eq!(m.offsets[3], 2);
    assert_eq!(m.offsets[5], 0);
    for _ in 0..320 {
        m.tick();
    }
    if let Some(pearl) = m.tiles.iter().position(|&tile| tile == PEARL) {
        check_pearl(&mut m, pearl as u8);
    }
}

fn check_pearl(m: &mut Market, pearl: u8) {
    let j = if pearl < 20 { pearl + 5 } else { pearl - 5 };
    let color = m.tiles[usize::from(j)];
    let count = m.tiles.iter().filter(|&&v| v == color).count() + 1;
    let score = m.score;
    m.choose(pearl);
    m.choose(j);
    for _ in 0..7 {
        m.tick();
    }
    assert_eq!(m.phase, Phase::Burst);
    assert_eq!(m.clear.count_ones(), count as u32);
    assert_eq!(m.score, score + count as u16);
}

#[test]
fn sweep_delivers_one_special_and_its_swap_sells_the_other_colour() {
    let mut m = Market::new(12, 0);
    m.tiles = [
        0, 0, 1, 0, 3, 2, 1, 0, 3, 2, 3, 4, 2, 3, 4, 1, 2, 3, 4, 0, 2, 3, 4, 0, 1,
    ];
    m.choose(2);
    m.choose(7);
    for _ in 0..325 {
        m.tick();
    }
    assert_eq!(m.phase, Phase::Waiting);
    assert_eq!(m.tiles.iter().filter(|&&tile| tile == PEARL).count(), 1);
    let pearl = m.tiles.iter().position(|&tile| tile == PEARL).unwrap();
    check_pearl(&mut m, pearl as u8);
}

#[test]
fn generated_lights_start_unlit_and_have_a_walkable_solution() {
    let mut distinct = [false; 256];
    for seed in 0..2048 {
        let mut b = Beacon::new(seed, (seed % 10) as u16);
        distinct[(b.glass & 255) as usize] = true;
        assert!(b.lamps.count_ones() >= if seed % 10 >= 2 { 3 } else { 2 });
        assert!(
            b.beam.shore != Some(b.end) || b.beam.lit & b.lamps != b.lamps,
            "seed {seed}"
        );
        for _ in 0..b.par {
            if b.solved {
                break;
            }
            assert_ne!(b.beam.lit & (1 << b.suggested), 0);
            b.turn(b.suggested);
        }
        assert!(b.solved, "seed {seed}");
        assert_eq!(b.beam.shore, Some(b.end));
        assert_eq!(b.beam.lit & b.lamps, b.lamps);
    }
    assert!(distinct.into_iter().filter(|&v| v).count() > 100);
}

#[test]
fn all_nine_catches_are_obtainable_with_one_button_but_constant_reeling_snaps() {
    for assist in [false, true] {
        for spot in 0..3 {
            let mut seen = 0;
            for seed in 0..3 {
                let mut rod = Fishing::new(seed, spot, seen, assist);
                rod.press(true);
                rod.press(false);
                for _ in 0..130 {
                    if rod.stage == Cast::Bite {
                        break;
                    }
                    rod.tick();
                }
                assert_eq!(rod.stage, Cast::Bite);
                rod.press(true);
                let mut snap = Fishing::new(seed, spot, seen, assist);
                snap.stage = Cast::Reeling;
                snap.press(true);
                for _ in 0..420 {
                    snap.tick();
                    if !rod.finished() {
                        rod.press(!rod.dart() && !rod.warning() && rod.tension < 680);
                        rod.tick();
                    }
                }
                assert_eq!(snap.stage, Cast::Snapped);
                assert_eq!(rod.stage, Cast::Landed);
                assert_eq!(rod.fish / 3, spot);
                assert_eq!(seen & (1 << rod.fish), 0);
                seen |= 1 << rod.fish;
            }
            assert_eq!(seen.count_ones(), 3);
        }
    }
}

#[test]
fn pause_visits_do_not_bank_a_live_catch_or_move_the_checkpoint() {
    let mut g = start();
    g.trip.catch = 50;
    g.act(Command::Back);
    let elapsed = g.sea.elapsed;
    visit(&mut g, Game::Beacon);
    solve(&mut g);
    assert!(g.pier.receipt.loaded);
    assert_eq!(g.sea.elapsed, elapsed);
    g.act(Command::Back);
    g.act(Command::Back);
    assert_eq!(g.page, Page::Pause);
    assert_eq!(g.trip.catch, 50);
    let mut buf = [0; SAVE_LEN];
    g.encode_into(&mut buf).unwrap();
    let mut reopened = game();
    reopened.restore(Checkpoint::decode(&buf).unwrap());
    assert_eq!(reopened.page, Page::Sea);
    assert_eq!(reopened.trip.catch, 0);
    assert_eq!(reopened.ledger.ready, Game::Beacon.bit());
    assert_eq!(reopened.ledger.wins[2], 1);
    reopened.direction(1, true);
    assert!(reopened.ledger.loaded(Game::Beacon));
    assert_eq!(reopened.ledger.ready, 0);
    advance(&mut reopened, 8);
    reopened.direction(1, false);
    assert_eq!(reopened.sea.player.guard, sea::GUARD + 10);
}

#[test]
fn a_first_crossing_packet_imports_once_without_losing_ports_or_equipment() {
    let mut g = start();
    let mut bytes = [0; SAVE_LEN];
    g.home.found(Port::Beacon);
    g.mark();
    g.encode_into(&mut bytes).unwrap();
    let mut crossing = [0; 53];
    crossing[..49].copy_from_slice(&bytes[..49]);
    crossing[..4].copy_from_slice(b"SHT1");
    finish_packet(&mut crossing, 49);
    let mut resumed = game();
    resumed.restore(Checkpoint::decode(&crossing).unwrap());
    assert_eq!(resumed.home, g.home);
    assert_eq!(resumed.ledger, Ledger::default());
    resumed.encode_into(&mut bytes).unwrap();
    assert_eq!(&bytes[..4], b"SHT2");
    for (i, value) in [(55, 4), (60, 230), (69, 8), (70, 3)] {
        let mut bad = bytes;
        bad[i] = value;
        finish_packet(&mut bad, SAVE_LEN - 4);
        assert!(Checkpoint::decode(&bad).is_err());
    }
}

#[test]
fn optional_activities_keep_their_boards_bounded_in_memory() {
    assert!(
        core::mem::size_of::<Pier>() <= 160,
        "pier {}",
        core::mem::size_of::<Pier>()
    );
    let mut dice = Stream(0);
    for _ in 0..2048 {
        assert!(dice.pick(5) < 5);
    }
}

#[test]
fn leaving_during_a_finish_saves_once_and_identical_supplies_never_stack() {
    let mut g = game();
    visit(&mut g, Game::Beacon);
    for _ in 0..16 {
        let Board::Lights(b) = &g.pier.board else {
            panic!()
        };
        if b.solved {
            break;
        }
        let next = b.suggested;
        g.point_at(next);
    }
    g.act(Command::Back);
    assert_eq!(g.page, Page::Prize);
    assert_eq!(g.ledger.wins[2], 1);
    advance(&mut g, 120);
    g.act(Command::Back);
    visit(&mut g, Game::Beacon);
    solve(&mut g);
    assert_eq!(g.ledger.wins[2], 2);
    assert!(!g.pier.receipt.loaded);

    g.act(Command::Back);
    visit(&mut g, Game::Fishing);
    let Board::Rod(rod) = &mut g.pier.board else {
        unreachable!()
    };
    rod.stage = Cast::Landed;
    g.act(Command::Back);
    assert_eq!(g.ledger.caught().count_ones(), 1);

    g.act(Command::Back);
    visit(&mut g, Game::Market);
    let Board::Shells(b) = &mut g.pier.board else {
        unreachable!()
    };
    b.score = b.goal;
    g.act(Command::Back);
    assert_eq!(g.pier.receipt.stars, 1);
    assert_eq!(g.ledger.best, 24);
    assert_eq!(g.ledger.ready, 7);
    g.act(Command::Back);
    g.act(Command::Back);
    g.direction(1, true);
    assert_eq!((g.ledger.ready, g.ledger.active), (0, 7));
    g.act(Command::Back);
    visit(&mut g, Game::Beacon);
    solve(&mut g);
    let mut save = [0; SAVE_LEN];
    g.encode_into(&mut save).unwrap();
    let mut back = game();
    back.restore(Checkpoint::decode(&save).unwrap());
    back.direction(1, true);
    assert_eq!((back.ledger.ready, back.ledger.active), (4, 7));
    back.sea.shots[0] = Some(Shot {
        kind: Ammo::Spark,
        pos: back.sea.player.pos,
        ttl: 5,
        ..Shot::default()
    });
    back.sea.high = true;
    advance(&mut back, 1);
    assert_eq!(back.trip.hearts, 3);
    assert!(!back.ledger.loaded(Game::Fishing));
    back.sea.high = false;
    back.sea.elapsed = PERIOD - 1;
    advance(&mut back, 1);
    assert_eq!(back.trip.catch, 8);
    assert!(!back.ledger.loaded(Game::Market));
}

#[test]
fn buttons_alone_control_swaps_rotation_fishing_and_the_log() {
    let mut g = game();
    g.act(Command::Pier);
    g.direction(2, true);
    g.direction(2, true);
    assert_eq!(g.pier.chosen, Game::Beacon);
    g.act(Command::Confirm);
    for _ in 0..16 {
        let Board::Lights(b) = &g.pier.board else {
            panic!()
        };
        if b.solved {
            break;
        }
        let i = b.suggested;
        for _ in 0..4 {
            if g.pier.cursor % 4 != i % 4 {
                g.direction(2, true);
            }
            if g.pier.cursor / 4 != i / 4 {
                g.direction(8, true);
            }
        }
        assert_eq!(g.pier.cursor, i);
        g.act(Command::Confirm);
    }
    g.act(Command::Back);
    assert_eq!(g.page, Page::Prize);
    g.act(Command::Back);
    g.direction(1, true);
    g.act(Command::Confirm);
    g.direction(1, true);
    assert_eq!(g.pier.spot, 2);
    g.reel(true);
    g.reel(false);
    for _ in 0..150 {
        if matches!(g.meter(), Meter::Rod(Cast::Bite, ..)) {
            break;
        }
        advance(&mut g, 1);
    }
    for _ in 0..360 {
        if g.page == Page::Prize {
            break;
        }
        if let Meter::Rod(_, _, dart, tight) = g.meter() {
            g.reel(!dart && !tight);
        }
        advance(&mut g, 1);
    }
    assert_eq!(g.page, Page::Prize);
    assert_eq!(g.ledger.caught().count_ones(), 1);
    g.act(Command::Journal);
    assert!(g.selection >= 6);
    let mate = Companion::ALL[g.selection as usize];
    g.act(Command::Confirm);
    assert_eq!(g.sailing_with(), Some(mate));
    g.direction(8, true);
    assert!(g.selection < 3);
    g.act(Command::Confirm);
    assert_eq!(g.sailing_with(), Some(mate));
    g.act(Command::Back);
    g.direction(1, true);
    g.act(Command::Confirm);
    assert!(matches!(g.pier.board, Board::Shells(_)));
    g.act(Command::Confirm);
    g.direction(8, true);
    g.act(Command::Confirm);
    assert!(matches!(&g.pier.board,Board::Shells(b) if b.phase==Phase::Swap));
}

#[test]
fn rotating_at_the_pier_keeps_the_first_crossing_within_reach() {
    let mut g = Town::new((1280, 720));
    visit(&mut g, Game::Market);
    g.resize((240, 320));
    g.resize((256, 256));
    g.act(Command::Back);
    g.act(Command::Back);
    assert_eq!(g.page, Page::Sea);
    let fresh = game();
    assert_eq!(g.sea.player.pos, fresh.sea.player.pos);
    for (on_return, expected) in g.sea.loot.iter().zip(fresh.sea.loot) {
        assert_eq!(
            on_return.as_ref().map(|item| item.pos),
            expected.map(|item| item.pos)
        );
    }
    g.tap(pos(191, 183));
    advance(&mut g, 75);
    assert_eq!(g.sea.caught, 2);
}

#[test]
fn a_side_trip_preserves_the_unspent_fraction_of_a_combat_tick() {
    let mut g = start();
    let initial = g.sea.elapsed;
    g.advance_ms(19);
    g.act(Command::Back);
    visit(&mut g, Game::Market);
    g.advance_ms(3);
    g.act(Command::Back);
    g.act(Command::Back);
    g.act(Command::Confirm);
    assert_eq!(g.page, Page::Sea);
    g.advance_ms(1);
    assert_eq!(g.sea.elapsed, initial + 1);
}

#[test]
fn crossing_a_window_boundary_neither_braces_nor_keeps_walking() {
    let mut g = game();
    g.direction(1, true);
    advance(&mut g, 12);
    g.blur();
    g.direction(1, false);
    assert!(within(g.steering.direction, 0));
    assert_eq!(g.sea.player.guard, 0);
    g.visibility(false);
    let before = g.sea.elapsed;
    g.advance_ms(400);
    g.visibility(true);
    g.advance_ms(1000);
    assert_eq!(g.sea.elapsed, before);
    g.advance_ms(20);
    assert_eq!(g.sea.elapsed, before + 1);
    g.direction(1, true);
    assert!(!within(g.steering.direction, 0));
}
