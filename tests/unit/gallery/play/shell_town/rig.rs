use super::*;
use Fitting::{Tool as T, Trigger as M};
use Tool::{Barbs, Fan, Raft, Whistle};
use Trigger::{Guard, Hook, Rudder};

fn take(g: &mut Town, kind: Prize) {
    g.sea.loot[0] = Some(Pickup {
        kind,
        pos: g.sea.player.pos,
        ..Default::default()
    });
    g.gather();
}

fn land(g: &mut Town) {
    g.sea.elapsed = PERIOD - 1;
    advance(g, 1);
    assert_eq!(g.page, Page::Landfall);
}

fn two_fights() -> Town {
    let mut g = start();
    assert_eq!(g.outfit.offers.bundles, 0);
    g.outfit.offers.parts = [M(Hook), M(Guard), T(Whistle), T(Fan), T(Raft), M(Rudder)];
    take(&mut g, Prize::Logs);
    assert_eq!(g.hud().bundles, 1);
    g.act(Command::Tide);
    assert_eq!(g.page, Page::Refit);
    g.act(Command::Keep);
    g.act(Command::Confirm);
    assert_eq!(g.trip.catch, 0);
    assert_eq!(g.outfit.active[0].trigger, Some(Hook));
    land(&mut g);
    g.act(Command::Confirm);
    g.direction(1, true);
    g.direction(1, false);
    assert_eq!(g.trip.leg, 1);
    g.outfit.offers.parts = [T(Whistle), T(Barbs), M(Rudder), T(Raft), T(Fan), M(Guard)];
    g.sea.elapsed = 500;
    g
}

#[test]
fn one_deck_can_try_a_whistle_keep_it_or_look_for_a_raft() {
    for n in 0..4 {
        let mut g = two_fights();
        let start = g.trip.catch;
        for _ in 0..n {
            take(&mut g, Prize::Logs);
        }
        let opts = g.outfit.offers.parts;
        let time = g.sea.elapsed;
        g.act(Command::Tide);
        assert_eq!(g.outfit.preview(0).pattern(), Some(23));
        g.act(Command::Side);
        assert_eq!(
            g.outfit.preview(0),
            Pair {
                trigger: None,
                tool: Some(Whistle)
            }
        );
        g.act(Command::Back);
        assert_eq!(g.page, Page::Sea);
        g.act(Command::Back);
        g.act(Command::Tide);
        advance(&mut g, 2500);
        assert_eq!(g.sea.elapsed, time);
        assert_eq!(g.outfit.offers.parts, opts);
        g.act(Command::Back);
        assert_eq!(g.page, Page::Pause);
        g.act(Command::Back);
        g.act(Command::Tide);
        g.act(Command::Keep);
        assert_eq!(g.outfit.offers.keep, n != 0);
        if n == 2 {
            g.act(Command::More);
            assert!(g.outfit.preview(0).matched());
            g.act(Command::Confirm);
            assert_eq!(g.page, Page::Refit);
            assert_eq!(g.trip.catch, start + 2);
            g.act(Command::Back);
            assert!(!g.outfit.offers.keep);
            g.act(Command::Keep);
            g.act(Command::Skip);
            assert_eq!(g.trip.catch, start + 2);
            assert!(g.outfit.active[0].tool.is_none());
            continue;
        }
        let tool = if n == 3 {
            g.act(Command::More);
            Raft
        } else {
            Whistle
        };
        g.act(Command::Confirm);
        assert!(g.sea.high);
        assert_eq!(g.outfit.active[0].tool, Some(tool));
        assert_eq!(g.trip.catch, start);
        assert_eq!(g.hud().bundles, 0);
        assert_eq!(g.outfit.bounty, Bounty::Open);
        land(&mut g);
        assert_eq!(g.outfit.active[0].tool, (n != 0).then_some(tool));
        assert_eq!(g.outfit.active, g.outfit.rig.sides);
        g.act(Command::Back);
        assert!(!g.outfit.rig.filled());
    }
}

#[test]
fn only_a_bundle_can_be_spent_and_opening_a_menu_freezes_the_completed_step() {
    let mut g = start();
    g.home.timber = 289;
    g.sea.buddy = Some(Companion::Clown);
    take(&mut g, Prize::Chest);
    take(&mut g, Prize::Pearl);
    assert!(g.hud().skip);
    assert_eq!(g.hud().timber, 13);
    g.act(Command::Tide);
    g.act(Command::Keep);
    assert_eq!(g.outfit.tip, Tip::Keep);
    assert_eq!(g.outfit.offers.price(), 0);
    g.act(Command::More);
    assert_eq!(g.outfit.tip, Tip::More);
    g.act(Command::Back);
    take(&mut g, Prize::Logs);
    assert_eq!(g.hud().timber, 15);
    assert_eq!(g.hud().bundles, 1);
    let message = (g.notice, g.amount, g.notice_ticks);
    g.act(Command::Forge);
    advance(&mut g, 500);
    g.act(Command::Back);
    assert_eq!((g.notice, g.amount, g.notice_ticks), message);
    g.trip.catch = u16::MAX;
    take(&mut g, Prize::Logs);
    assert_eq!(g.hud().bundles, 2);
    g.act(Command::Tide);
    g.act(Command::Select(2));
    g.act(Command::Keep);
    g.act(Command::Side);
    assert!(!g.outfit.offers.keep);
    g.act(Command::More);
    g.act(Command::Back);
    assert_eq!(g.selection, 2);
    g.act(Command::Keep);
    g.ledger.active = Game::Market.bit();
    g.trip.catch = 15;
    g.act(Command::Confirm);
    assert_eq!((g.trip.catch, g.home.timber), (22, 289));
    assert_eq!(g.ledger.active, 0);
    g.act(Command::Skip);
    g.act(Command::Tide);
    assert_eq!(g.trip.catch, 22);
}

#[test]
fn the_last_step_picks_up_wood_before_opening_once_and_cancels_the_old_drag() {
    let mut g = start();
    let p = g.sea.player.pos;
    g.touch(p, p);
    g.touch(p, p + pos(30, 0));
    g.sea.player.distance = Fixed::from_int(18);
    g.sea.elapsed = PERIOD - 1;
    g.sea.loot[0] = Some(Pickup {
        kind: Prize::Logs,
        pos: p,
        ..Default::default()
    });
    g.advance_ms(160);
    assert_eq!(g.page, Page::Refit);
    assert_eq!(g.sea.elapsed, PERIOD);
    assert!(g.pad().is_none());
    assert_eq!(g.outfit.offers.bundles, 1);
    g.act(Command::Back);
    assert_eq!(g.focus, Some(Command::Skip));
    g.act(Command::Skip);
    g.release(false);
    assert!(g.sea.high);
    assert_eq!(g.sea.elapsed, 0);
    assert_eq!(g.sea.player.guard, 0);
    assert_eq!(g.outfit.bounty, Bounty::None);
    for cmd in [Command::Confirm, Command::Back] {
        let mut g = game();
        g.awake = true;
        g.sea.elapsed = PERIOD - 1;
        g.sea.loot[0] = Some(Pickup {
            kind: Prize::Chest,
            pos: g.sea.player.pos,
            ..Default::default()
        });
        g.advance_ms(160);
        assert_eq!(g.page, Page::Forge);
        g.act(cmd);
        if cmd == Command::Confirm {
            assert_eq!(g.page, Page::Refit);
            assert_eq!(g.hud().bundles, 0);
        } else {
            assert_eq!(g.page, Page::Sea);
            assert!(g.sea.high);
        }
    }
}

#[test]
fn early_start_windows_are_inclusive_and_wrecks_never_credit_overflow() {
    for t in [499, 500, 749, 750, 751] {
        let mut g = start();
        g.sea.caught = 0;
        g.sea.elapsed = t;
        g.act(Command::Tide);
        assert_eq!(g.page == Page::Refit, t >= 500);
        if t >= 500 {
            g.act(Command::Skip);
            assert_eq!(g.outfit.bounty == Bounty::Open, t <= 750);
        }
    }
    let mut g = start();
    g.home.timber = u16::MAX - 2;
    g.trip.catch = 9;
    assert_eq!(g.home.landing(&g.trip, false), 2);
    g.act(Command::Back);
    g.act(Command::Other);
    g.act(Command::Confirm);
    assert_eq!(g.wrecked, 2);
    assert_eq!(g.home.timber, u16::MAX);
}

fn resume(g: &Town) -> Town {
    let mut packet = [0; SAVE_LEN];
    g.encode_into(&mut packet).unwrap();
    let saved = Checkpoint::decode(&packet).unwrap();
    let mut restored = game();
    restored.restore(saved);
    restored
}
#[test]
fn completed_nine_tide_pier_record_upgrades_without_reading_the_old_checksum_as_gear() {
    let old = [
        83, 72, 84, 50, 109, 1, 31, 1, 1, 0, 0, 1, 0, 1, 0, 1, 0, 0, 0, 24, 0, 1, 0, 0, 0, 9, 0, 0,
        0, 5, 0, 1, 0, 240, 160, 184, 68, 151, 4, 0, 0, 0, 0, 0, 0, 143, 191, 94, 1, 0, 0, 1, 0, 0,
        0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 111, 0, 0, 0, 64, 95, 243, 110, 60, 15, 0, 0, 112, 0,
        8, 128, 213, 171,
    ];
    let checkpoint = Checkpoint::decode(&old).unwrap();
    let mut g = game();
    g.restore(checkpoint);
    assert_eq!(g.home.record, 9);
    assert_eq!(g.home.towns(), 3);
    assert_eq!(g.home.timber, 365);
    assert_eq!(g.outfit.rig, Rig::default());
    let mut new = [0; SAVE_LEN];
    g.encode_into(&mut new).unwrap();
    assert_eq!(&new[..4], b"SHT3");
    assert_eq!(&new[4..80], &old[4..80]);
    assert_eq!(&new[80..92], &[0; 12]);
    assert_eq!(Checkpoint::decode(&new).unwrap(), checkpoint);
    assert!(Checkpoint::decode(&old[..80]).is_err());
}

#[test]
fn outfitting_only_commits_when_landing_and_does_not_charge_an_old_account() {
    let mut g = two_fights();
    let checkpoint = resume(&g);
    assert_eq!(checkpoint.outfit.rig.sides[0].trigger, Some(Hook));
    let before = g.trip.catch;
    take(&mut g, Prize::Logs);
    g.act(Command::Tide);
    g.act(Command::Keep);
    g.act(Command::Confirm);
    assert_eq!(g.outfit.rig.sides[0].tool, Some(Whistle));
    assert_eq!(g.trip.catch, before);
    let restored = resume(&g);
    assert_eq!(restored.outfit.rig, checkpoint.outfit.rig);
    assert_eq!(restored.trip.catch, before);
    assert_ne!(g.outfit.rig, restored.outfit.rig);
    land(&mut g);
    g.act(Command::Loadout);
    g.act(Command::SwapTools);
    let landed = resume(&g);
    assert_eq!(landed.page, Page::Landfall);
    assert_eq!(landed.outfit.rig.sides[1].tool, Some(Whistle));
    assert_eq!(landed.outfit.rig.sides[0].trigger, Some(Hook));
    g.act(Command::SwapTools);
    assert_eq!(resume(&g).outfit.rig.sides[0].tool, Some(Whistle));
}

#[test]
fn every_sail_only_charges_on_departure_and_shows_the_promised_part_after_restore() {
    for id in 0..36 {
        let mut g = start();
        g.home.found(Port::Beacon);
        g.outfit.rig.collect([Some(id), None]);
        g.act(Command::Back);
        g.act(Command::Other);
        g.act(Command::Confirm);
        g.act(Command::Confirm);
        assert_eq!(g.page, Page::Haven);
        g.home.timber = 100;
        g.act(Command::Confirm);
        g.act(Command::Select(1));
        for _ in 0..2 {
            g.act(Command::Sails);
            g.act(Command::Confirm);
            assert_eq!(g.page, Page::Patterns);
            assert_eq!(g.outfit.pattern(g.selection), id);
            g.act(Command::Confirm);
            assert_eq!(g.page, Page::Chart);
            assert_eq!(g.selection, 1);
            assert_eq!(g.home.timber, 100);
        }
        g.act(Command::Confirm);
        assert_eq!(g.home.timber, 84);
        let saved = resume(&g);
        assert_eq!(saved.home.timber, 84);
        assert_eq!(saved.outfit.rig.booked, id + 1);
        let hand = saved.outfit.offers.parts;
        assert_eq!(hand, g.outfit.offers.parts);
        assert!(hand[..3].contains(&M(TRIGGERS[id as usize / 6])));
    }
}

#[test]
fn invalid_socket_pairs_sails_and_challenges_fail_before_restore() {
    let g = two_fights();
    let mut b = [0; SAVE_LEN];
    g.encode_into(&mut b).unwrap();
    assert_eq!(b[80], 4);
    for (offset, value) in [
        (80, 7),
        (81, 7),
        (82, 4),
        (88, 16),
        (89, 1),
        (90, 1),
        (91, 1),
        (91, 4),
    ] {
        let mut bad = b;
        bad[offset] = value;
        finish_packet(&mut bad, SAVE_LEN - 4);
        assert!(Checkpoint::decode(&bad).is_err(), "{offset}");
    }
    b[81] = 1;
    b[83] = 1;
    finish_packet(&mut b, SAVE_LEN - 4);
    assert!(Checkpoint::decode(&b).is_err());
}

#[test]
fn motion_preference_survives_restore_without_changing_a_wave_or_enabling_pursuit() {
    let mut g = game();
    g.act(Command::Back);
    assert_eq!(g.page, Page::Pause);
    g.act(Command::Motion);
    g.act(Command::Sound);
    g.act(Command::Aid);
    assert!(g.home.reduce_motion && g.home.quiet && g.home.assist);
    let restored = resume(&g);
    assert_eq!(restored.home, g.home);
    assert!(!restored.outfit.rig.pursuit);
    g.act(Command::Book);
    let before = g.sea.elapsed;
    for _ in 0..48 {
        g.advance_ms(80);
        assert!(matches!(g.postcard_time(), 0 | 52));
    }
    assert_eq!(g.sea.elapsed, before);
    g.act(Command::Back);
    g.act(Command::Motion);
    assert!(!resume(&g).home.reduce_motion);
}

#[test]
fn pursuit_rewards_each_complete_coast_once_over_thirty_tides_with_reloads() {
    let mut g = start();
    for n in 0..30u32 {
        let challenge = n >= 3 && n / 3 % 2 == 1;
        assert_eq!(g.outfit.rig.pursuit, challenge);
        assert_eq!(g.trip.cleared, n);
        assert_eq!(u32::from(g.trip.leg), n % 3);
        g.awake = true;
        g.sea.loot.fill(None);
        g.sea.elapsed = 751;
        take(&mut g, Prize::Logs);
        let catch = g.trip.catch;
        let slots = g.outfit.offers.parts;
        for _ in 0..7 {
            g.act(Command::Tide);
            assert_eq!(g.page, Page::Refit);
            g.act(Command::Side);
            g.act(Command::Keep);
            advance(&mut g, 70);
            g.act(Command::Back);
            assert_eq!(g.trip.catch, catch);
            assert_eq!(g.outfit.offers.parts, slots);
        }
        g.act(Command::Tide);
        g.act(Command::Keep);
        g.act(Command::Confirm);
        assert_eq!(g.trip.catch, catch - 1);
        assert_eq!(g.page, Page::Sea);
        g.order = Default::default();
        g.sea.kills = 0;
        g.sea.loot.fill(None);
        g.sea.foes.fill(None);
        g.sea.elapsed = PERIOD - 1;
        let boss = n % 3 == 2;
        if boss {
            g.sea.boss.locks = 0;
            g.sea.boss.hurt = 1;
        }
        advance(&mut g, 1);
        let bonus = if boss && challenge { CHASE_REWARD } else { 0 };
        assert_eq!(g.trip.catch, catch - 1 + 4 + bonus);
        assert_eq!(u16::from(g.outfit.reward), bonus);
        assert_eq!(g.outfit.rig.pursuit, challenge && !boss);
        let saved = g.trip.catch;
        g = resume(&g);
        assert_eq!(g.trip.catch, saved);
        if boss {
            assert_eq!(g.page, Page::Found);
            g.act(Command::Select((n / 3 % 3) as u8));
            g.act(Command::Confirm);
        }
        assert_eq!(g.page, Page::Landfall);
        g = resume(&g);
        assert_eq!(g.trip.catch, saved);
        g.act(Command::Confirm);
        if boss {
            assert_eq!(g.page, Page::Passage);
            g.act(Command::Select(((n / 3 + 1) % 2) as u8));
            g.act(Command::Confirm);
        }
        assert_eq!(g.page, Page::Sea);
        assert_eq!(g.trip.catch, saved);
        g = resume(&g);
    }
    assert_eq!(g.home.record, 30);
    assert_eq!(g.home.towns(), 10);
    g.act(Command::Back);
    g.act(Command::Other);
    g.act(Command::Confirm);
    assert!(!g.outfit.rig.pursuit);
    assert!(!g.outfit.rig.filled());
}

#[test]
fn timer_ripples_are_observable_between_seconds_and_respect_reduced_motion() {
    let mut g = Town::new((256, 256));
    g.home.built = 1;
    g.awake = true;
    g.ready_step = 500;
    for (age, on) in [
        (0, true),
        (19, true),
        (20, false),
        (41, false),
        (42, true),
        (61, true),
        (62, false),
        (84, false),
    ] {
        g.sea.elapsed = g.ready_step + age;
        g.home.reduce_motion = false;
        assert_eq!(g.hud().ripple, on);
        g.home.reduce_motion = true;
        assert!(g.hud().skip && !g.hud().ripple);
    }
    g.home.reduce_motion = false;
    g.sea.elapsed = g.ready_step;
    g.sea.high = true;
    assert!(!g.hud().ripple);
}
