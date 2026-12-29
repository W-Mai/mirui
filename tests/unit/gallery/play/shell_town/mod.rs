use super::save::{Checkpoint, SAVE_LEN};
use super::sea::{pos, within};
use super::*;
use crate::gallery::play::expeditions::finish_packet;

mod companion;
mod pier;
mod rig;
mod skills;

fn game() -> Town {
    Town::new((256, 256))
}

fn advance(g: &mut Town, ticks: usize) {
    for _ in 0..ticks {
        g.advance_ms(20);
    }
}

fn start() -> Town {
    let mut g = game();
    g.tap(g.sea.size.at(191, 183));
    advance(&mut g, 85);
    assert_eq!(g.page, Page::Forge);
    assert_eq!(g.hud().timber, 20);
    g.act(Command::Confirm);
    assert_eq!(g.page, Page::Sea);
    assert!(g.home.has(Gear::Cannon));
    assert_eq!(g.hud().timber, 0);
    g
}

#[test]
fn first_launch_waits_for_direction_and_a_preview_costs_nothing() {
    let mut g = game();
    advance(&mut g, 300);
    assert_eq!(g.sea.elapsed, 0);
    g.tap(g.sea.size.at(154, 153));
    advance(&mut g, 45);
    assert_eq!(g.hud().timber, 19);
    g.tap(g.sea.size.at(191, 183));
    advance(&mut g, 45);
    let time = g.sea.elapsed;
    assert_eq!(g.page, Page::Forge);
    for i in 0..3 {
        g.act(Command::Select(i));
        advance(&mut g, 50);
        assert_eq!(g.hud().timber, 20);
        assert_eq!(g.home.built, 0);
        assert_eq!(g.sea.elapsed, time);
    }
    g.act(Command::Confirm);
    assert!(g.home.has(Gear::Sail));
    assert_eq!(g.hud().timber, 0);
    assert_eq!(g.page, Page::Sea);
}

#[test]
fn touch_keyboard_and_cancel_have_deliberately_different_release_rules() {
    let mut g = game();
    g.touch(pos(30, 80), pos(30, 80));
    g.touch(pos(30, 80), pos(106, 80));
    advance(&mut g, 7);
    assert!(g.sea.player.pos.x > 117);
    g.release(true);
    assert_eq!(g.sea.player.guard, 0);
    g.direction(1, true);
    advance(&mut g, 9);
    g.direction(1, false);
    assert_eq!(g.sea.player.guard, GUARD);
    advance(&mut g, 11);
    g.release(false);
    assert_eq!(g.sea.player.guard, GUARD - 11);
    advance(&mut g, 20);
    assert_eq!(g.sea.player.guard, 0);
}

#[test]
fn resize_carries_the_same_run_in_all_aspects_without_stretching_the_crab() {
    let mut g = start();
    let original = g.sea.player.pos;
    let elapsed = g.sea.elapsed;
    let home = g.home;
    g.touch(pos(49, 50), pos(49, 50));
    g.touch(pos(49, 50), pos(60, 80));
    for dims in [(240, 320), (480, 320), (240, 240), (600, 300), (256, 256)] {
        g.resize(dims);
        assert_eq!(g.home, home);
        assert_eq!(g.sea.elapsed, elapsed);
        assert_eq!(g.sea.size.width.min(g.sea.size.height), 256);
        assert!(g.steering.pad.is_none());
        assert_eq!(g.sea.player.guard, 0);
    }
    assert!(within(g.sea.player.pos - original, 1));
}

#[test]
fn parrying_a_jelly_spark_can_charge_and_throw_without_an_extra_hit() {
    let mut g = start();
    g.sea.high = true;
    g.sea.spawn = 300;
    g.sea.player.guard = GUARD;
    g.sea.shots[2] = Some(Shot {
        kind: Ammo::Spark,
        pos: g.sea.player.pos,
        ttl: 5,
        ..Shot::default()
    });
    advance(&mut g, 1);
    assert_eq!(g.trip.hearts, 3);
    assert_eq!(g.sea.player.guard, 0);
    assert_ne!(g.sea.player.ready, 0);
    assert_eq!(g.home.offer(Gear::Lamp, 0), Build::Short(32));
    g.direction(2, true);
    assert_eq!(g.sea.player.dash, DASH);
    let x = g.sea.player.pos.x + Fixed::from_int(g.sea.coast.x);
    advance(&mut g, DASH as usize);
    assert!(g.sea.player.pos.x + Fixed::from_int(g.sea.coast.x) > x + Fixed::from_int(35));
    assert_eq!(g.sea.player.ready, 0);
}

#[test]
fn hidden_pages_stop_combat_and_retreat_only_risks_fresh_timber() {
    let mut g = start();
    g.home.timber = 111;
    g.trip.catch = 7;
    g.act(Command::Confirm);
    let elapsed = g.sea.elapsed;
    for action in [Command::Book, Command::Next, Command::Back, Command::Other] {
        g.act(action);
        advance(&mut g, 900);
        assert_eq!(g.sea.elapsed, elapsed);
    }
    assert_eq!(g.page, Page::Retreat);
    g.act(Command::Confirm);
    assert_eq!(g.page, Page::Wreck);
    assert_eq!(g.home.timber, 114);
    assert_eq!(g.trip.catch, 0);
    assert!(g.home.has(Gear::Cannon));
}

#[test]
fn a_stolen_lantern_requires_three_live_reflections_then_becomes_a_town() {
    let mut g = start();
    g.trip.leg = 2;
    g.trip.cleared = 2;
    g.sea.caught = 4;
    g.act(Command::Tide);
    assert_eq!(g.page, Page::Refit);
    g.act(Command::Skip);
    for lock in (1..=3).rev() {
        assert_eq!(g.sea.boss.locks, lock);
        g.sea.player.guard = GUARD;
        g.sea.shots[0] = Some(Shot {
            kind: Ammo::Fire,
            pos: g.sea.player.pos,
            ttl: 5,
            ..Shot::default()
        });
        advance(&mut g, 1);
        g.direction(4, true);
        g.direction(4, false);
        advance(&mut g, 28);
    }
    advance(&mut g, 40);
    assert_eq!(g.page, Page::Found);
    g.act(Command::Select(1));
    g.act(Command::Confirm);
    assert_eq!(g.page, Page::Landfall);
    assert_eq!(g.home.towns(), 1);
    assert_eq!(g.home.hull(), Hull::Jade);
    assert_eq!(g.home.slots(), 2);
    assert!(g.home.aided_by(Port::Mill));
    g.act(Command::Back);
    assert_eq!(g.page, Page::Haven);
    let wood = g.home.timber;
    g.act(Command::Claim);
    let after = g.home.timber;
    assert_eq!(after, wood + 8);
    g.act(Command::Claim);
    assert_eq!(g.home.timber, after);
    assert_eq!(g.page, Page::Haven);
    assert_eq!(g.menu().collected, 8);
    advance(&mut g, HZ.into());
    assert_eq!(g.menu().collected, 0);
    g.act(Command::Claim);
    assert_eq!(g.page, Page::Sea);
}

#[test]
fn dock_work_replaces_oldest_and_never_recharges_for_a_built_mount() {
    let mut home = Home {
        timber: 220,
        ..Home::default()
    };
    let mut catch = 0;
    assert!(!home.rig(Gear::Lamp, &mut catch));
    assert!(home.rig(Gear::Net, &mut catch));
    home.found(Port::Fishery);
    assert!(home.rig(Gear::Cannon, &mut catch));
    assert!(home.rig(Gear::Sail, &mut catch));
    assert_eq!(home.deck, [Some(Gear::Cannon), Some(Gear::Sail), None]);
    let after = home.timber;
    assert!(home.rig(Gear::Cannon, &mut catch));
    assert!(home.rig(Gear::Net, &mut catch));
    assert_eq!(home.timber, after);
    assert_eq!(home.deck, [Some(Gear::Sail), Some(Gear::Net), None]);
}

#[test]
fn checkpoint_rejects_damaged_bytes_and_impossible_decks_before_restore() {
    let mut g = start();
    g.sea.high = true;
    g.sea.elapsed = PERIOD - 1;
    advance(&mut g, 1);
    let mut bytes = [0; SAVE_LEN];
    g.encode_into(&mut bytes).unwrap();
    let saved = Checkpoint::decode(&bytes).unwrap();
    let mut new = Town::new((320, 480));
    new.restore(saved);
    assert_eq!(new.page, Page::Landfall);
    assert_eq!(new.sea.size, Sea::new((320, 480)));
    assert_eq!(new.trip, g.trip);
    assert_eq!(new.home, g.home);
    for len in 0..SAVE_LEN {
        assert!(Checkpoint::decode(&bytes[..len]).is_err());
    }
    for bit in 0..SAVE_LEN * 8 {
        let mut invalid = bytes;
        invalid[bit / 8] ^= 1 << (bit % 8);
        assert!(Checkpoint::decode(&invalid).is_err());
    }
    bytes[9] = bytes[8];
    finish_packet(&mut bytes, SAVE_LEN - 4);
    assert!(Checkpoint::decode(&bytes).is_err());
}

#[test]
fn route_rotation_and_the_boss_cycle_outlive_full_counters() {
    let mut g = start();
    g.trip.cleared = u32::MAX;
    g.home.record = u32::MAX;
    g.home.ports = [u16::MAX; 3];
    g.home.voyages = u32::MAX;
    g.home.timber = u16::MAX;
    let mut routes = 0u16;
    for n in 0..1020 {
        g.awake = true;
        assert_eq!(g.trip.round(), (n % 3 + 1) as u8);
        routes |= 1 << (g.trip.route as u8);
        g.sea.high = true;
        g.sea.elapsed = PERIOD - 1;
        advance(&mut g, 1);
        if g.page == Page::Found {
            g.act(Command::Confirm);
        }
        assert_eq!(g.page, Page::Landfall);
        g.act(Command::Confirm);
        if n % 3 == 2 {
            assert_eq!(g.page, Page::Passage);
            g.act(Command::Confirm);
        }
    }
    assert_eq!(routes, 255);
}

#[test]
fn first_diagonal_tap_picks_up_both_logs_on_square_wide_and_tall_screens() {
    for viewport in [
        (240, 240),
        (256, 256),
        (320, 240),
        (240, 320),
        (480, 320),
        (320, 480),
        (390, 844),
        (844, 390),
        (256, 1024),
        (1024, 256),
    ] {
        let mut g = Town::new(viewport);
        g.tap(g.sea.size.at(191, 183));
        advance(&mut g, 235);
        assert_eq!((g.page, g.hud().timber), (Page::Forge, 20), "{viewport:?}");
    }
}

#[test]
fn loot_spreads_out_without_burying_the_stranded_sailor() {
    let mut g = game();
    let beach = pos(28, 81);
    g.sea.loot.fill(None);
    g.sea.rocks[0] = Some(pos(57, 82));
    g.sea.drop_at(Prize::Sailor, beach);
    let rescue = g.sea.loot[0].unwrap();
    assert_eq!(rescue.kind, Prize::Sailor);
    assert!(g.sea.depth(rescue.pos) >= 7);
    for _ in 0..8 {
        g.sea.drop_at(Prize::Logs, beach);
    }
    assert_eq!(g.sea.loot.iter().flatten().count(), 9);
    for entry in g.sea.loot.iter().flatten().skip(1) {
        assert!(!within(entry.pos - rescue.pos, 26));
        assert!(!within(entry.pos - g.sea.rocks[0].unwrap(), 26));
    }
}

#[test]
fn rotation_preserves_projectile_aim_and_speed_and_stops_a_drag() {
    let mut g = start();
    g.sea.rocks.fill(None);
    g.sea.player.pos = pos(181, 154);
    let origin = pos(55, 75);
    g.sea.shots[0] = Some(Shot {
        pos: origin,
        velocity: unit(g.sea.player.pos - origin) * Fixed::from_int(2),
        ttl: 91,
        kind: Ammo::Fire,
    });
    g.resize((280, 661));
    let shot = g.sea.shots[0].unwrap();
    let target = g.sea.player.pos - shot.pos;
    assert!((shot.velocity.length() - Fixed::from_int(2)).abs() < Fixed::from_ratio(1, 20));
    assert!((unit(target) - unit(shot.velocity)).length() < Fixed::from_ratio(1, 20));
    g.sea.player.pos = pos(152, 64);
    g.resize((800, 310));
    assert!(g.sea.player.pos.y >= g.depth_limit());
}

#[test]
fn rest_uses_the_haul_before_the_bank_and_survives_reopening() {
    let mut g = start();
    g.trip.hearts = 1;
    g.home.timber = 11;
    g.trip.catch = 5;
    g.sea.high = true;
    g.sea.elapsed = PERIOD - 1;
    advance(&mut g, 1);
    assert_eq!(g.page, Page::Landfall);
    assert_eq!(g.trip.catch, 9);
    g.act(Command::Rest);
    assert_eq!((g.trip.hearts, g.trip.catch, g.home.timber), (2, 1, 11));
    let mut bytes = [0; SAVE_LEN];
    g.encode_into(&mut bytes).unwrap();
    let mut reopened = game();
    reopened.restore(Checkpoint::decode(&bytes).unwrap());
    assert_eq!(reopened.page, Page::Landfall);
    assert_eq!(reopened.trip, g.trip);
    reopened.act(Command::Rest);
    reopened.act(Command::Rest);
    assert_eq!(
        (
            reopened.trip.hearts,
            reopened.trip.catch,
            reopened.home.timber
        ),
        (3, 0, 4)
    );
    reopened.trip.hearts = 2;
    reopened.act(Command::Rest);
    assert_eq!((reopened.trip.hearts, reopened.home.timber), (2, 4));
    reopened.act(Command::Confirm);
    assert_eq!(reopened.trip.hearts, 2);
    assert_eq!(reopened.trip.leg, 1);
}

#[test]
fn pearls_reward_a_short_detour_and_wash_away_outside_the_net() {
    let mut g = start();
    g.sea.loot.fill(None);
    g.sea.high = true;
    g.sea.weather = Weather::Moon;
    g.sea.elapsed = 64;
    g.sea.spawn = 300;
    advance(&mut g, 1);
    let i = g
        .sea
        .loot
        .iter()
        .position(|p| p.is_some_and(|p| p.kind == Prize::Pearl))
        .unwrap();
    let prize = g.sea.loot[i].unwrap();
    g.sea.player.pos = prize.pos;
    advance(&mut g, 1);
    assert_eq!(g.trip.catch, 8);
    assert!(g.sea.loot[i].is_none());
    g.sea.player.pos = pos(45, 86);
    g.sea.loot[i] = Some(Pickup {
        age: 299,
        pos: pos(190, 180),
        ..prize
    });
    advance(&mut g, 1);
    assert!(g.sea.loot[i].is_none());
    assert_eq!(g.trip.catch, 8);
}

#[test]
fn a_pause_before_moving_preserves_the_first_hint_and_cannot_mint_a_guard() {
    let mut g = game();
    g.act(Command::Back);
    g.act(Command::Back);
    assert_eq!(g.notice, Notice::Steering);
    g.touch(pos(25, 117), pos(25, 117));
    g.touch(pos(25, 117), pos(52, 117));
    advance(&mut g, 20);
    g.act(Command::Back);
    g.release(false);
    assert_eq!(g.sea.player.guard, 0);
    g.act(Command::Back);
    g.release(false);
    assert_eq!(g.sea.player.guard, 0);
}

#[test]
fn fleets_can_invest_in_owned_ports_without_spending_the_current_haul() {
    let mut g = start();
    g.home.timber = 39;
    g.home.found(Port::Mill);
    g.show(Page::Haven);
    g.from_port = true;
    g.act(Command::Fleet);
    g.act(Command::Upgrade);
    assert_eq!(g.home.timber, 39);
    g.home.timber = 1000;
    g.act(Command::Select(0));
    g.act(Command::Upgrade);
    assert_eq!(g.home.timber, 1000);
    g.act(Command::Select(1));
    for (rank, remaining) in [(1, 960), (2, 870), (3, 690), (3, 690)] {
        g.act(Command::Upgrade);
        assert_eq!(g.home.timber, remaining);
        assert_eq!(g.home.rank, [0, rank, 0]);
        assert_eq!(g.home.escort_interval(), 53 - 4 * u16::from(rank));
    }
    let mut buf = [0; SAVE_LEN];
    g.encode_into(&mut buf).unwrap();
    let mut restored = game();
    restored.restore(Checkpoint::decode(&buf).unwrap());
    assert_eq!(restored.page, Page::Haven);
    assert_eq!(restored.home, g.home);
    assert_eq!(restored.trip, g.trip);

    restored.home.found(Port::Beacon);
    assert_eq!(restored.home.escort_interval(), 53);
    restored.act(Command::Fleet);
    restored.act(Command::Upgrade);
    restored.act(Command::Confirm);
    restored.act(Command::Confirm);
    restored.act(Command::Confirm);
    restored.touch(pos(25, 85), pos(25, 85));
    restored.sea.player.distance = Fixed::from_int(9);
    restored.release(false);
    assert_eq!(restored.sea.player.guard, GUARD + 2);
    restored.home.found(Port::Fishery);
    restored.home.improve(Port::Fishery);
    let before = restored.home.salvage;
    restored.trip.cleared = 1;
    restored.home.settle(&restored.trip, true);
    assert_eq!(restored.home.salvage, before + 10);
}

#[test]
fn an_unbuilt_harbour_cannot_have_a_saved_rank() {
    let mut g = game();
    g.home.rank[2] = 1;
    g.mark();
    let mut buf = [0; SAVE_LEN];
    g.encode_into(&mut buf).unwrap();
    assert!(Checkpoint::decode(&buf).is_err());
}

#[test]
fn a_single_drag_crosses_many_screens_and_a_tap_keeps_the_same_world_destination() {
    for dims in [(256, 256), (240, 320), (480, 320), (320, 240), (320, 480)] {
        let mut g = Town::new(dims);
        g.tap(g.sea.size.at(191, 183));
        advance(&mut g, 240);
        g.act(Command::Select(2));
        g.act(Command::Confirm);
        assert!(g.home.has(Gear::Sail));
        let a = pos(28, 180);
        g.touch(a, a);
        g.touch(a, a + pos(40, 0));
        let old = g.sea.coast.x;
        advance(&mut g, 560);
        assert_eq!(g.page, Page::Sea);
        assert!(
            g.sea.coast.x > old + 900,
            "{dims:?} at {:?}",
            g.sea.player.pos
        );
        assert_eq!(g.steering.pad, Some(a + pos(16, 0)));
        g.release(true);
        let target = g.sea.player.pos - pos(94, 13);
        let absolute = target + pos(g.sea.coast.x, g.sea.coast.y);
        g.tap(target);
        advance(&mut g, 75);
        assert!(within(
            absolute - g.sea.player.pos - pos(g.sea.coast.x, g.sea.coast.y),
            5
        ));
        let origin = g.sea.player.pos + pos(g.sea.coast.x, g.sea.coast.y);
        g.resize((736, 310));
        g.resize((240, 385));
        assert!(within(
            origin - g.sea.player.pos - pos(g.sea.coast.x, g.sea.coast.y),
            1
        ));
    }
}

#[test]
fn generated_coasts_share_edges_in_every_quadrant_and_remember_looted_sites() {
    let mut g = game();
    for x in -18..18 {
        for y in -18..18 {
            let coast = &g.sea.coast;
            let mask = coast.tile(x, y);
            assert_eq!((mask & 10) >> 1, coast.tile(x + 1, y) & 5);
            assert_eq!(mask >> 2, coast.tile(x, y + 1) & 3);
        }
    }
    let here = g.sea.coast.tile(-5, 7);
    g.sea.pan(455, -178);
    let reef = g
        .sea
        .coast
        .reefs(0, 0, 256, 256)
        .find(|r| r.cache.is_some())
        .unwrap();
    let (_, cache) = reef.cache.unwrap();
    g.sea.player.pos = cache;
    g.gather();
    let count = g.sea.loot.iter().flatten().count();
    g.sea.pan(-1150, 444);
    g.sea.pan(1150, -444);
    let again = g
        .sea
        .coast
        .reefs(0, 0, 256, 256)
        .find(|r| r.sector == reef.sector)
        .unwrap();
    assert_eq!(again.base, reef.base);
    assert_eq!(again.kind, reef.kind);
    assert_eq!(again.cache, None);
    assert!(g.sea.loot.iter().flatten().count() <= count);
    assert_eq!(g.sea.coast.tile(-5, 7), here);
}

#[test]
fn a_full_pool_of_loose_items_does_not_block_coastal_rewards() {
    for prize in [Prize::Sailor, Prize::Chest] {
        let mut g = start();
        let entry = g
            .sea
            .coast
            .reefs(-1000, -1000, 1000, 1000)
            .find(|r| r.cache.is_some_and(|(kind, _)| kind == prize))
            .unwrap();
        let (_, at) = entry.cache.unwrap();
        g.sea.pan(at.x.to_int() - 128, at.y.to_int() - 128);
        g.sea.player.pos = pos(128, 128);
        g.sea.loot.fill(Some(Pickup {
            pos: pos(230, 222),
            kind: Prize::Logs,
            age: 1,
            towed: false,
        }));
        g.gather();
        g.gather();
        assert!(g.sea.loot.iter().all(Option::is_some));
        if prize == Prize::Chest {
            assert_eq!(g.trip.catch, 5);
        } else {
            assert_eq!(g.home.rescues, 1);
        }
        assert!(
            g.sea
                .coast
                .reefs(0, 0, 256, 256)
                .any(|r| r.sector == entry.sector && r.cache.is_none())
        );
    }
}

#[test]
fn dragging_straight_past_the_launch_reef_works_with_no_sail() {
    for direction in [pos(1, 0), pos(0, 1), pos(-1, 0), pos(0, -1)] {
        let mut g = start();
        let p = g.sea.player.pos;
        let at = p + direction * Fixed::from_int(32);
        let first = pos(g.sea.coast.x, g.sea.coast.y) + p;
        g.sea.rocks = [Some(at), None, None, None];
        let anchor = pos(80, 150);
        g.touch(anchor, anchor);
        g.touch(anchor, anchor + direction * Fixed::from_int(32));
        for _ in 0..630 {
            g.scuttle();
        }
        let moved = pos(g.sea.coast.x, g.sea.coast.y) + g.sea.player.pos - first;
        assert!(moved.dot(direction) > 780, "{direction:?} {moved:?}");
    }
}

#[test]
fn steering_looks_ahead_but_rising_water_does_not_recenter_the_world() {
    for heading in [pos(1, 0), pos(-1, 0), pos(0, 1), pos(0, -1)] {
        let mut g = game();
        g.tap(g.sea.size.at(191, 183));
        advance(&mut g, 100);
        g.act(Command::Select(2));
        g.act(Command::Confirm);
        let here = pos(146, 152);
        g.touch(here, here);
        g.touch(here, here + heading * Fixed::from_int(50));
        advance(&mut g, 520);
        assert_eq!(g.page, Page::Sea);
        let p = g.sea.player.pos;
        assert!((p - pos(128, 141)).dot(heading) < 4, "{heading:?} {p:?}");
        let a = &g.sea.coast;
        let low = (a.x, a.y, a.tile(a.x.div_euclid(TILE), a.y.div_euclid(TILE)));
        g.act(Command::Tide);
        assert_eq!(g.page, Page::Refit);
        g.act(Command::Skip);
        assert!(g.sea.high);
        let b = &g.sea.coast;
        assert_eq!(
            low,
            (b.x, b.y, b.tile(b.x.div_euclid(TILE), b.y.div_euclid(TILE)))
        );
        let start = pos(b.x, b.y);
        assert!(g.pad().is_none());
        g.touch(here, here);
        g.touch(here, here + heading * Fixed::from_int(50));
        advance(&mut g, 360);
        assert_eq!(g.page, Page::Sea);
        let end = pos(g.sea.coast.x, g.sea.coast.y);
        assert!((end - start).dot(heading) > 510);
    }
}

mod interaction;

mod orders;

#[test]
fn harbour_effects_use_the_active_rank_and_only_pay_one_boat_when_founding() {
    for rank in 0..=3 {
        let mut g = start();
        let wood = 8 + 2 * u16::from(rank);
        g.home.rank = [rank; 3];
        g.home.found(Port::Fishery);
        g.trip.cleared = 3;
        g.trip.leg = 2;
        g.home.settle(&g.trip, true);
        assert_eq!(g.home.collect(), wood);
        g.trip.leg = 0;
        g.home.settle(&g.trip, true);
        assert_eq!(g.home.collect(), wood);
        g.trip.cleared = 0;
        g.home.settle(&g.trip, false);
        assert_eq!(g.home.claimable(), 0);
        assert_eq!(g.home.escort_interval(), 53);
        g.home.found(Port::Mill);
        assert_eq!(g.home.escort_interval(), 53 - 4 * u16::from(rank));
        assert_eq!(g.home.collect(), 8);
        g.trip.cleared = 1;
        g.home.settle(&g.trip, true);
        assert_eq!(g.home.collect(), 4);
        g.home.found(Port::Beacon);
        for assist in [false, true] {
            g.home.assist = assist;
            g.sea.player.distance = Fixed::from_int(7);
            g.lift(false);
            let base = if assist { 38 } else { GUARD };
            assert_eq!(g.sea.player.guard, base + 2 * rank);
        }
    }
}
