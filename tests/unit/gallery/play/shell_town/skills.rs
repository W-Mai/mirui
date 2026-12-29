use super::super::rig::Offers;
use super::super::skills::Skills;
use super::*;

fn fight(pair: Pair) -> Town {
    let mut g = game();
    g.home.built = Gear::Net.bit();
    g.home.deck[0] = Some(Gear::Net);
    g.awake = true;
    g.sea.high = true;
    g.trip.leg = 2;
    g.sea.boss.locks = 3;
    g.sea.spawn = 500;
    g.sea.player.pos = pos(100, 140);
    g.sea.loot.fill(None);
    g.outfit.active[0] = pair;
    g.prepare_skills(false);
    g
}

fn enemy(g: &mut Town, i: usize, x: i32, y: i32) {
    g.sea.skills.spawned(i);
    g.sea.foes[i] = Some(Enemy {
        hp: 6,
        pos: pos(x, y),
        time: 80,
        ..Default::default()
    });
}

fn signal(g: &mut Town, t: Trigger) {
    match t {
        Trigger::Wheel => {
            for _ in 0..36 {
                g.sea.player.velocity = pos(2, 0);
                g.paddle(pos(98, 140), pos(100, 140), pos(0, 0));
            }
        }
        Trigger::Ratchet => {
            for _ in 0..3 {
                g.player_hit(None);
            }
        }
        Trigger::Rudder => g.turned(g.sea.player.pos, None),
        Trigger::Hook => g.picked_wood(),
        Trigger::Guard => g.blocked(g.sea.player.pos),
        Trigger::Bell => g.sea.elapsed = 200,
    }
}

fn step(g: &mut Town, n: u16) {
    for _ in 0..n {
        g.sea.elapsed += 1;
        g.advance_skills();
    }
}

#[test]
fn all_36_pairs_fire_without_changing_a_single_fireball_or_opening_a_lock() {
    for id in 0..36u8 {
        let pair = Pair::from_pattern(id);
        let mut g = fight(pair);
        enemy(&mut g, 0, 110, 140);
        g.sea.shots.fill(Some(Shot {
            kind: Ammo::Fire,
            ttl: 50,
            ..Default::default()
        }));
        signal(&mut g, pair.trigger.unwrap());
        g.advance_skills();
        step(&mut g, 40);
        assert!(g.sea.skills.sides[0].fired, "{id}");
        assert!(g.sea.foes[0].unwrap().hp < 6, "{id}");
        assert!(
            g.sea
                .shots
                .iter()
                .flatten()
                .all(|s| s.kind == Ammo::Fire && s.ttl == 50)
        );
        assert_eq!(g.sea.shots.iter().flatten().count(), MAX_SHOTS);
        assert_eq!(g.sea.boss.locks, 3);
        g.win_sails();
        assert_eq!(g.outfit.rig.displayed, id + 1);
        assert!(g.outfit.rig.owns(id));
    }
}

#[test]
fn linked_pins_split_and_a_single_trigger_never_rearms_itself() {
    for (id, hp) in [(0, 5), (6, 4)] {
        let mut g = fight(Pair::from_pattern(id));
        enemy(&mut g, 0, 130, 140);
        signal(&mut g, TRIGGERS[id as usize / 6]);
        g.advance_skills();
        assert_eq!(g.sea.foes[0].unwrap().hp, hp);
        assert_eq!(g.sea.skills.sides[0].progress, 0);
    }
    let mut g = fight(Pair {
        trigger: Some(Trigger::Ratchet),
        tool: None,
    });
    for i in 0..3 {
        enemy(&mut g, i, 125, 140);
    }
    for _ in 0..8 {
        g.player_hit(Some(0));
    }
    g.player_hit(Some(1));
    g.advance_skills();
    assert!(!g.sea.skills.sides[0].fired);
    g.player_hit(None);
    g.advance_skills();
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    assert_eq!(g.sea.foes[1].unwrap().hp, 6);
    for _ in 0..17 {
        g.player_hit(None);
    }
    step(&mut g, 74);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    step(&mut g, 1);
    assert_eq!(g.sea.foes[0].unwrap().hp, 4);
    step(&mut g, 120);
    assert_eq!(g.sea.foes[0].unwrap().hp, 4);
}

#[test]
fn tools_wait_a_second_for_a_real_target_and_never_count_a_miss_as_a_sail() {
    let mut g = fight(Pair::from_pattern(23));
    g.prepare_skills(true);
    enemy(&mut g, 0, 125, 140);
    enemy(&mut g, 1, 150, 140);
    g.sea.player.thrown = Some(0);
    g.sea.foes[1].as_mut().unwrap().mode = Move::Thrown;
    step(&mut g, 61);
    g.win_sails();
    assert_eq!(g.outfit.rig.count(), 0);
    g.sea.player.thrown = None;
    g.sea.foes[1].as_mut().unwrap().mode = Move::Swim;
    step(&mut g, 11);
    assert_eq!(g.sea.foes[0].unwrap().hp, 6);
    g.picked_wood();
    step(&mut g, 27);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    assert_eq!(g.sea.foes[1].unwrap().hp, 5);
    let mut g = fight(Pair {
        trigger: None,
        tool: Some(Tool::Fan),
    });
    enemy(&mut g, 0, 130, 140);
    step(&mut g, 99);
    assert_eq!(g.sea.foes[0].unwrap().hp, 6);
    step(&mut g, 1);
    assert_eq!(g.sea.foes[0].unwrap().hp, 4);
    step(&mut g, 299);
    assert_eq!(g.sea.foes[0].unwrap().hp, 4);
    step(&mut g, 1);
    assert_eq!(g.sea.foes[0].unwrap().hp, 2);
}

#[test]
fn lightning_chains_through_water_and_rocks_cut_off_rays_and_swimmers() {
    for (id, hits) in [(1, 2), (7, 4)] {
        let pair = Pair::from_pattern(id);
        let mut g = fight(pair);
        for i in 0..5 {
            enemy(&mut g, i, 120 + i as i32 * 31, 140);
        }
        signal(&mut g, pair.trigger.unwrap());
        g.advance_skills();
        assert_eq!(
            g.sea.foes.iter().flatten().filter(|e| e.hp < 6).count(),
            hits
        );
    }
    for id in [0, 1, 7, 23, 35] {
        let pair = Pair::from_pattern(id);
        let mut g = fight(pair);
        signal(&mut g, pair.trigger.unwrap());
        g.sea.rocks[0] = Some(pos(130, 130));
        g.trip.leg = 0;
        g.sea.player.pos = pos(88, 130);
        enemy(&mut g, 0, 168, 130);
        step(&mut g, 14);
        assert!(!g.sea.skills.sides[0].fired);
        assert_eq!(g.sea.foes[0].unwrap().hp, 6);
        g.sea.rocks.fill(None);
        step(&mut g, 34);
        assert!(g.sea.foes[0].unwrap().hp < 6, "{id}");
    }
}

#[test]
fn fire_stays_on_the_actual_path_and_an_impact_is_consumed_once_per_enemy() {
    let mut g = fight(Pair::from_pattern(14));
    g.sea.player.ready = 5;
    g.counter(pos(1, 0));
    for _ in 0..10 {
        g.scuttle();
        step(&mut g, 1);
    }
    let v = &g.sea.skills.sides[0].effect;
    assert_eq!(v.count, 3);
    assert_eq!(
        &v.points[..3],
        &[pos(100, 140), pos(124, 140), pos(148, 140)]
    );
    for i in 0..4 {
        enemy(&mut g, i, 123, 140);
    }
    step(&mut g, 32);
    for i in 0..4 {
        assert_eq!(g.sea.foes[i].unwrap().hp, if i < 3 { 5 } else { 6 });
    }
    let mut g = fight(Pair::from_pattern(2));
    enemy(&mut g, 0, 103, 143);
    signal(&mut g, Trigger::Ratchet);
    step(&mut g, 3);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    enemy(&mut g, 0, 106, 140);
    step(&mut g, 4);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    enemy(&mut g, 1, 105, 144);
    step(&mut g, 4);
    assert_eq!(g.sea.foes[1].unwrap().hp, 6);
}

#[test]
fn a_guard_must_actually_stop_an_attack_and_the_second_shock_stays_at_the_block() {
    let mut g = fight(Pair::from_pattern(28));
    g.sea.boss.volley = 1300;
    g.sea.player.recoil = 180;
    g.outfit.bounty = Bounty::Open;
    g.ledger.active = Game::Fishing.bit();
    let hit = Shot {
        kind: Ammo::Spark,
        pos: g.sea.player.pos,
        ttl: 42,
        ..Default::default()
    };
    g.sea.shots[0] = Some(hit);
    g.skirmish();
    assert_eq!(g.outfit.bounty, Bounty::Open);
    g.sea.player.guard = GUARD;
    g.sea.shots[0] = Some(hit);
    g.skirmish();
    enemy(&mut g, 0, 117, 140);
    g.advance_skills();
    assert_eq!(g.outfit.bounty, Bounty::Blocked);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    g.sea.player.pos = pos(180, 129);
    step(&mut g, 24);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    step(&mut g, 1);
    assert_eq!(g.sea.foes[0].unwrap().hp, 4);
    assert_eq!(g.sea.skills.sides[0].effect.origin, pos(100, 140));
    g.trip.leg = 0;
    let before = g.trip.catch;
    g.sea.elapsed = PERIOD - 1;
    advance(&mut g, 1);
    assert_eq!(g.page, Page::Landfall);
    assert_eq!(g.trip.catch, before + 6);
}

#[test]
fn the_bell_has_a_minimum_interval_and_a_wheel_does_not_count_current_or_camera_motion() {
    let mut g = fight(Pair::from_pattern(35));
    enemy(&mut g, 0, 159, 140);
    enemy(&mut g, 1, 121, 152);
    for _ in 0..99 {
        g.ally_hit();
        g.ally_hit();
        step(&mut g, 1);
    }
    assert!(!g.sea.skills.sides[0].fired);
    step(&mut g, 1);
    assert_eq!(g.sea.skills.sides[0].effect.count, 2);
    step(&mut g, 24);
    assert!(g.sea.foes.iter().flatten().any(|f| f.mode == Move::Stun));
    let mut g = fight(Pair::from_pattern(7));
    for _ in 0..75 {
        g.paddle(pos(0, 0), pos(1, 0), pos(1, 0));
        g.paddle(pos(1, 0), pos(1, 0), pos(1, 0));
    }
    g.resize((320, 240));
    assert_eq!(g.sea.skills.sides[0].progress, 0);
    g.sea.player.velocity = pos(3, 0);
    for _ in 0..35 {
        g.paddle(pos(0, 0), pos(3, 0), pos(1, 0));
    }
    assert_eq!(g.sea.skills.sides[0].progress, 70 * 64);
}

#[test]
fn rafts_hit_distinct_foes_and_never_remove_bullets() {
    let mut g = fight(Pair::from_pattern(21));
    enemy(&mut g, 0, 125, 140);
    enemy(&mut g, 1, 75, 140);
    g.picked_wood();
    g.advance_skills();
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    assert_eq!(g.sea.foes[1].unwrap().hp, 5);
    assert!(within(g.sea.foes[0].unwrap().pos - pos(137, 140), 1));
    assert!(within(g.sea.foes[1].unwrap().pos - pos(63, 140), 1));
    assert_eq!(g.sea.skills.sides[0].effect.gone, 3);
}

#[test]
fn all_legal_left_right_loadouts_can_draw_two_mixed_groups_without_duplicates() {
    let mut n = 0;
    let mut totals = [0u32; 12];
    for left in 0..49u8 {
        for right in 0..49u8 {
            let socket = |k: u8| Pair {
                trigger: TRIGGERS.get(usize::from(k / 7)).copied(),
                tool: TOOLS.get(usize::from(k % 7)).copied(),
            };
            let sides = [socket(left), socket(right)];
            if sides[0].trigger.is_some() && sides[0].trigger == sides[1].trigger
                || sides[0].tool.is_some() && sides[0].tool == sides[1].tool
            {
                continue;
            }
            let rig = Rig {
                sides,
                ..Default::default()
            };
            n += 1;
            let offers = Offers::draw(367 + 57 * n, &rig);
            for (i, &p) in offers.parts.iter().enumerate() {
                assert!(!offers.parts[..i].contains(&p));
                assert!(!sides.iter().any(|s| s.replaced(p) == Some(p)));
                totals[p.index() as usize] += 1;
            }
            for group in offers.parts.chunks_exact(3) {
                assert!(group.iter().any(|p| matches!(p, Fitting::Trigger(_))));
                assert!(group.iter().any(|p| matches!(p, Fitting::Tool(_))));
            }
        }
    }
    assert_eq!(n, 1849);
    assert!(totals.iter().all(|i| (720..1100).contains(i)), "{totals:?}");
    assert!(
        core::mem::size_of::<Skills>()
            + core::mem::size_of::<Outfit>()
            + core::mem::size_of::<Rig>()
            <= 512
    );
}

#[test]
fn the_whistle_crosses_distinct_targets_and_stuns_only_the_first() {
    let pair = Pair::from_pattern(35);
    let mut g = fight(pair);
    enemy(&mut g, 0, 170, 102);
    enemy(&mut g, 1, 170, 178);
    let mut v = g.attack(pair, g.sea.player.pos, &[], false).unwrap();
    assert_eq!(v.count, 2);
    assert!(v.school(0, 0).y > v.school(1, 0).y);
    assert!(v.school(0, 24).y < v.school(1, 24).y);
    assert_eq!(v.school(0, 24), pos(170, 102));
    assert_eq!(v.school(1, 24), pos(170, 178));
    for _ in 0..24 {
        v.tick(&mut g, pair);
    }
    assert!(g.sea.foes.iter().flatten().all(|e| e.hp == 5));
    assert_eq!(
        g.sea
            .foes
            .iter()
            .flatten()
            .filter(|e| e.mode == Move::Stun && e.time == 12)
            .count(),
        1
    );
    g.sea.foes[1] = None;
    let v = g.attack(pair, g.sea.player.pos, &[], false).unwrap();
    assert_eq!(v.count, 1);
}

#[test]
fn a_busy_sea_defers_the_pennant_instead_of_overwriting_a_live_enemy() {
    let mut g = fight(Pair::default());
    g.trip.leg = 0;
    g.sea.boss.locks = 0;
    g.outfit.rig.pursuit = true;
    for i in 0..8 {
        enemy(&mut g, i, 108, 150);
    }
    g.sea.elapsed = 450;
    assert!(!g.pursue(false));
    assert!(g.sea.skills.chase.visible());
    for i in [500, 649, 650] {
        g.sea.elapsed = i;
        assert!(!g.pursue(false));
        assert!(
            g.sea
                .foes
                .iter()
                .flatten()
                .all(|e| e.hp == 6 && e.rush == 0)
        );
    }
    assert!(!g.sea.skills.chase.visible());
    g.sea.foes[1..].fill(None);
    g.sea.elapsed = 680;
    assert!(g.pursue(true));
    let at = g.sea.skills.chase.at;
    assert!(g.sea.skills.chase.visible());
    assert_eq!(g.sea.foes.iter().flatten().count(), 1);
    g.sea.elapsed = 729;
    assert!(!g.pursue(false));
    assert_eq!(g.sea.foes.iter().flatten().count(), 1);
    g.sea.elapsed = 730;
    assert!(!g.pursue(false));
    assert!(!g.sea.skills.chase.visible());
    let e = g.sea.foes[1].unwrap();
    assert_eq!(e.pos, at);
    assert_eq!((e.hp, e.rush, e.kind), (5, 1, Foe::Urchin));
    g.sea.elapsed = 1200;
    g.pursue(false);
    assert!(g.sea.skills.chase.visible());
    g.sea.player.pos = g.sea.skills.chase.at;
    g.sea.elapsed = 1250;
    g.pursue(false);
    assert_eq!(g.sea.foes.iter().flatten().count(), 2);
    assert!(!g.sea.skills.chase.visible());
}
