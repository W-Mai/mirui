use super::*;

fn logbook() -> Town {
    let mut town = game();
    town.ledger.fish = [30; 9];
    town.ledger.stars = [1, 2, 3];
    town.ledger.wins = [1, 9, 1];
    town.ledger.best = 38;
    town.ledger.ready = 7;
    town.home.found(Port::Fishery);
    town.home.built = Gear::Cannon.bit();
    town.home.deck[0] = Some(Gear::Cannon);
    town
}

fn reopen(town: &Town) -> Town {
    let mut bytes = [0; SAVE_LEN];
    town.encode_into(&mut bytes).unwrap();
    let mut result = game();
    result.restore(Checkpoint::decode(&bytes).unwrap());
    result
}

#[test]
fn a_pause_can_pack_a_different_ally_but_never_replaces_the_one_at_sea() {
    let mut g = logbook();
    g.mark();
    g.act(Command::Pier);
    g.act(Command::Journal);
    g.act(Command::Select(4));
    g.act(Command::Partner);
    g.act(Command::Back);
    g.act(Command::Back);
    assert_eq!(g.sailing_with(), Some(Companion::Seahorse));
    g.direction(2, true);
    advance(&mut g, 10);
    g.direction(2, false);
    assert_eq!(g.sea.player.guard, GUARD + 15);
    g.act(Command::Back);
    g.act(Command::Pier);
    g.act(Command::Journal);
    g.act(Command::Select(8));
    g.act(Command::Partner);
    assert_eq!(g.menu().sailing_with, Some(Companion::Seahorse));
    assert_eq!(g.menu().ledger.buddy, Some(Companion::Ray));
    let after = reopen(&g);
    assert_eq!(after.ledger.active, 7);
    assert_eq!(after.sailing_with(), Some(Companion::Ray));
    assert_eq!(g.sailing_with(), Some(Companion::Seahorse));
    g.act(Command::Partner);
    assert_eq!(reopen(&g).sailing_with(), None);
}

#[test]
fn a_trained_companion_keeps_its_skill_after_swapping_shipmates_and_reopening() {
    let mut g = logbook();
    g.page = Page::Landfall;
    g.trip.leg = 2;
    g.ledger.ready = 7;
    g.home.timber = TRAIN_COST - 1;
    for mate in Companion::ALL {
        g.ledger.buddy = Some(mate);
        g.act(Command::Train);
        assert_eq!(g.ledger.trainee(), Some(mate));
        g.trip.catch = TRAIN_COST + 10;
        g.act(Command::Train);
        g.act(Command::Train);
        assert_eq!(g.trip.catch, 10);
        assert_eq!(g.ledger.trainee(), None);
        let after = reopen(&g);
        assert_eq!(after.ledger, g.ledger);
        assert_eq!(after.home.timber, TRAIN_COST - 1);
        g.trip.catch = 0;
    }
    g.act(Command::Confirm);
    g.direction(2, true);
    assert_eq!(g.skill(Companion::Ray), 2);
    assert_eq!(g.skill(Companion::Seahorse), 0);
    assert_eq!(g.ledger.trained, 511);
    assert_eq!(g.ledger.active, 7);
    assert_eq!(reopen(&g).ledger, g.ledger);
}

#[test]
fn a_valid_checksum_cannot_unlock_a_fish_or_give_it_training() {
    let mut g = logbook();
    g.ledger.fish[8] = 0;
    g.mark();
    let mut save = [0; SAVE_LEN];
    g.encode_into(&mut save).unwrap();
    for (k, mask) in [(37, 9 << 4), (37, 10 << 4), (70, 1 << 6), (70, 1 << 7)] {
        let mut bad = save;
        bad[k] |= mask;
        finish_packet(&mut bad, SAVE_LEN - 4);
        assert!(Checkpoint::decode(&bad).is_err());
    }
}

#[test]
fn perks_share_the_existing_guard_pickup_and_collision_rules() {
    let mut g = logbook();
    g.ledger.ready = 0;
    g.ledger.trained = 511;
    g.ledger.buddy = Some(Companion::Angler);
    g.direction(2, true);
    g.sea.loot.fill(None);
    g.sea.player.pos = pos(107, 130);
    g.sea.rocks[0] = Some(pos(130, 130));
    g.sea.drop_at(Prize::Logs, pos(151, 130));
    g.gather();
    assert_eq!(g.trip.catch, 0);
    g.sea.rocks[0] = None;
    for _ in 0..14 {
        g.gather();
    }
    assert_eq!(g.trip.catch, 1);
    g.sea.buddy = Some(Companion::Clown);
    g.sea.drop_at(Prize::Logs, g.sea.player.pos);
    g.gather();
    assert_eq!(g.trip.catch, 4);
    g.sea.buddy = Some(Companion::Butterfly);
    assert!(g.sea.drop_at(Prize::Sailor, g.sea.player.pos));
    let boat = g
        .sea
        .loot
        .iter()
        .flatten()
        .find(|p| p.kind == Prize::Sailor)
        .unwrap()
        .pos;
    assert!(g.sea.depth(boat) >= 7);
    g.sea.player.pos = boat;
    g.gather();
    assert_eq!(g.trip.catch, 12);
    g.sea.buddy = Some(Companion::Puffer);
    g.sea.shots[0] = Some(Shot {
        kind: Ammo::Spark,
        pos: g.sea.player.pos,
        ttl: 5,
        ..Shot::default()
    });
    g.sea.high = true;
    g.sea.spawn = 50;
    advance(&mut g, 1);
    assert_eq!(g.trip.hearts, 2);
    assert_eq!(g.sea.player.protection, 138);
}

#[test]
fn combat_partners_improve_different_attacks_without_bypassing_the_reef() {
    let target = || {
        Some(Enemy {
            mode: Move::Stun,
            time: 30,
            hp: 5,
            pos: pos(134, 130),
            ..Enemy::default()
        })
    };
    let mut g = logbook();
    g.ledger.trained = 511;
    g.sea.buddy = Some(Companion::Lion);
    g.sea.foes[0] = target();
    g.sea.player.pos = pos(109, 130);
    g.sea.spawn = 50;
    g.skirmish();
    assert_eq!(g.sea.foes[0].unwrap().hp, 2);
    g.sea.buddy = Some(Companion::Jelly);
    g.sea.player.recoil = 0;
    g.skirmish();
    assert_eq!(g.sea.player.recoil, 24);

    g.home.deck.fill(None);
    g.sea.buddy = Some(Companion::Ray);
    g.sea.shots.fill(None);
    g.sea.elapsed = 75;
    g.sea.player.pos = pos(76, 130);
    g.sea.rocks[0] = Some(pos(109, 130));
    g.skirmish();
    assert!(g.sea.shots.iter().all(Option::is_none));
    g.sea.rocks[0] = None;
    g.skirmish();
    assert!(
        g.sea
            .shots
            .iter()
            .flatten()
            .any(|shot| shot.kind == Ammo::Friend)
    );
}

#[test]
fn flying_fish_only_accelerate_a_swim_and_turn_behind_the_shell() {
    fn trial(wet: bool, mate: Option<Companion>) -> Fixed {
        let mut g = logbook();
        g.ledger.buddy = mate;
        g.sea.high = wet;
        g.sea.elapsed = RISE + 150;
        assert_eq!(g.sea.depth(g.sea.player.pos) > 0, wet);
        g.direction(2, true);
        for _ in 0..5 {
            g.scuttle();
        }
        let vx = g.sea.player.velocity.x;
        if mate.is_some() {
            g.direction(2, false);
            g.direction(1, true);
            assert_eq!(g.sea.wake_side, -31);
            for _ in 0..29 {
                let old = g.sea.wake_side;
                g.scuttle();
                assert!((g.sea.wake_side - old).abs() <= 3);
            }
            assert_eq!(g.sea.wake_side, 31);
        }
        vx
    }
    assert_eq!(trial(false, None), trial(false, Some(Companion::Flying)));
    assert!(trial(true, None) < trial(true, Some(Companion::Flying)));
}
