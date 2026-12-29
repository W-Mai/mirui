use super::*;

fn in_channel(gear: Gear) -> Town {
    let mut g = game();
    g.home.built = gear.bit();
    g.home.deck[0] = Some(gear);
    g.sea.rocks = [Some(pos(130, 130)), None, None, None];
    g.sea.loot.fill(None);
    g.sea.player.pos = pos(88, 130);
    g.sea.spawn = 400;
    g
}

#[test]
fn sail_cannot_drive_over_a_boulder_even_from_a_standing_start() {
    let mut g = in_channel(Gear::Sail);
    g.direction(2, true);
    for _ in 0..80 {
        g.scuttle();
        let delta = g.sea.player.pos - g.sea.rocks[0].unwrap();
        assert!(!within(delta, 16), "{delta:?}");
    }
    let p = g.sea.player.pos;
    assert!(p.x - g.sea.rocks[0].unwrap().x > 20);
}

#[test]
fn a_counter_can_break_a_cracked_rock_but_not_a_coral_island() {
    let mut g = in_channel(Gear::Sail);
    g.sea.player.ready = 20;
    g.direction(2, true);
    for _ in 0..DASH {
        g.scuttle();
    }
    assert!(g.sea.rocks[0].is_none());
    assert_eq!(
        g.sea
            .loot
            .iter()
            .flatten()
            .filter(|p| p.kind == Prize::Chest)
            .count(),
        1
    );

    let mut g = in_channel(Gear::Sail);
    g.sea.rocks.fill(None);
    let island = g.sea.coast.reefs(128, 0, 255, 127).next().unwrap();
    g.sea.player.pos = island.base - pos(58, 7);
    g.sea.player.ready = 20;
    g.direction(2, true);
    for _ in 0..DASH {
        g.scuttle();
        let target = pos(241 - g.sea.coast.x, 99 - g.sea.coast.y);
        assert!(target.x - g.sea.player.pos.x > 25);
    }
    assert_eq!(g.sea.player.dash, 0);
}

#[test]
fn a_net_cannot_pull_timber_through_a_rock() {
    let mut g = in_channel(Gear::Net);
    g.sea.player.pos = pos(104, 130);
    g.sea.loot[0] = Some(Pickup {
        kind: Prize::Logs,
        pos: pos(154, 130),
        ..Pickup::default()
    });
    for _ in 0..12 {
        g.gather();
    }
    assert_eq!(g.trip.catch, 0);
    let item = g.sea.loot[0].unwrap();
    assert!(!item.towed);
    assert_eq!(item.pos, pos(154, 130));
    g.sea.rocks[0] = None;
    for _ in 0..12 {
        g.gather();
    }
    assert_eq!(g.trip.catch, 1);
}

#[test]
fn an_enemy_charge_and_a_jelly_bolt_stop_on_the_near_face_of_a_rock() {
    let mut g = in_channel(Gear::Net);
    g.sea.player.pos = pos(105, 130);
    g.sea.foes[0] = Some(Enemy {
        hp: 3,
        mode: Move::Charge,
        pos: pos(160, 130),
        aim: pos(-1, 0),
        time: 35,
        ..Enemy::default()
    });
    g.sea.shots[0] = Some(Shot {
        kind: Ammo::Spark,
        pos: pos(158, 130),
        velocity: pos(-3, 0),
        ttl: 95,
    });
    for _ in 0..18 {
        g.skirmish();
    }
    assert!(g.sea.shots.iter().all(Option::is_none));
    assert_eq!(g.trip.hearts, 3);
    assert_eq!(g.sea.foes[0].unwrap().mode, Move::Stun);
    assert_ne!(g.notice, Notice::Parry);
}

fn world(g: &Town) -> Vec2 {
    g.sea.player.pos + pos(g.sea.coast.x, g.sea.coast.y)
}

#[test]
fn sand_surf_and_deep_water_follow_the_same_contour_through_a_pan_and_the_rising_tide() {
    let mut g = game();
    let dry = pos(111, 140);
    let deep = pos(200, 42);
    let depth = |g: &Town, at| g.sea.depth(at - pos(g.sea.coast.x, g.sea.coast.y));
    assert_eq!(depth(&g, dry), 0);
    assert_eq!(depth(&g, deep), DEEP);
    assert!((111..200).any(|x| (3..13).contains(&depth(&g, pos(x, 140)))));
    g.sea.pan(-37, 29);
    assert_eq!(depth(&g, dry), 0);
    assert_eq!(depth(&g, deep), DEEP);
    g.sea.high = true;
    let mut last = 0;
    for i in 0..=RISE {
        g.sea.elapsed = i;
        g.scuttle();
        let now = depth(&g, dry);
        assert!(now >= last);
        assert_eq!(depth(&g, deep), DEEP);
        last = now;
    }
    assert!(g.sea.flooded(0, 0) && last >= 11);
    assert_eq!(i32::from(g.sea.player.draft), last);
}

#[test]
fn a_sail_and_a_cross_current_do_not_push_the_crab_on_dry_ground() {
    let mut g = game();
    let mut s = in_channel(Gear::Sail);
    s.sea.player.pos = g.sea.player.pos;
    s.sea.rocks.fill(None);
    s.sea.weather = Weather::Current;
    g.direction(2, true);
    s.direction(2, true);
    for _ in 0..8 {
        g.scuttle();
        s.scuttle();
        assert_eq!(world(&g), world(&s));
    }
    for a in [&mut g, &mut s] {
        a.sea.high = true;
        a.sea.elapsed = RISE;
        a.sea.weather = Weather::Sun;
        for _ in 0..15 {
            a.scuttle();
        }
        assert!(a.sea.player.draft >= 11);
        assert!(
            a.sea
                .sparks
                .iter()
                .any(|b| b.effect == Effect::Wake && b.ttl > 0)
        );
    }
    assert!(s.sea.player.velocity.x > g.sea.player.velocity.x);
}

#[test]
fn tapping_a_boulder_stops_at_contact_but_a_destination_beyond_it_detours() {
    for through in [false, true] {
        let mut g = in_channel(Gear::Sail);
        let point = if through {
            pos(177, 130)
        } else {
            pos(130, 130)
        };
        g.tap(point);
        for _ in 0..135 {
            g.scuttle();
            assert!(g.sea.obstruction(g.sea.player.pos, 14).is_none());
        }
        let end = world(&g);
        if through {
            assert!(within(point - end, 5), "{end:?}");
        } else {
            assert!(end.x < 106 && end.x >= 98, "{end:?}");
        }
        assert!(g.steering.target.is_none());
    }
}

fn shoal_at(x: i32, y: i32, gear: Gear) -> (Town, Vec2) {
    let mut g = in_channel(gear);
    g.sea.rocks.fill(None);
    let shelf = g
        .sea
        .coast
        .reefs(256, -2048, 2048, 2048)
        .find(|r| r.kind == ReefKind::Shoal)
        .unwrap();
    let center = shelf.base;
    g.sea.pan(center.x.to_int() - x, center.y.to_int() - y);
    (g, center)
}

#[test]
fn a_boat_and_an_orbiting_urchin_cannot_sit_on_an_exposed_shoal() {
    let (mut g, _) = shoal_at(131, 130, Gear::Sail);
    g.home.ports = [1, 0, 0];
    g.home.befriended = 3;
    g.sea.high = true;
    g.sea.player.pos = pos(180, 106);
    g.sail_escorts();
    let boat = g.sea.escorts[0].unwrap();
    assert!(g.sea.obstruction(boat, 12).is_none());
    g.sea.player.pos = pos(131, 110);
    assert!(g.sea.obstruction(g.pet(), 7).is_none());
}

#[test]
fn towing_stops_if_a_shoal_intercepts_the_line() {
    let (mut g, _) = shoal_at(131, 130, Gear::Net);
    g.sea.player.pos = pos(131, 110);
    let cargo = pos(131, 151);
    g.sea.loot[0] = Some(Pickup {
        pos: cargo,
        kind: Prize::Logs,
        towed: true,
        ..Pickup::default()
    });
    g.gather();
    let item = g.sea.loot[0].unwrap();
    assert!(!item.towed);
    assert_eq!(item.pos, cargo);
}

#[test]
fn starting_a_lighthouse_fight_mid_jump_clears_the_coastal_landing() {
    let (mut g, _) = shoal_at(196, 131, Gear::Sail);
    g.trip.leg = 2;
    g.sea.caught = 4;
    g.sea.player.pos = pos(94, 130);
    g.sea.player.ready = 20;
    g.direction(2, true);
    for _ in 0..DASH {
        g.scuttle();
    }
    assert!(g.sea.player.skim > 0);
    g.act(Command::Tide);
    assert_eq!(g.page, Page::Refit);
    g.act(Command::Skip);
    assert_eq!(g.sea.boss.locks, 3);
    assert_eq!(g.sea.player.skim, 0);
    assert_eq!(g.sea.player.airtime, 0);
    g.scuttle();
    assert!(g.sea.sparks.iter().all(|b| b.ttl == 0));
}

#[test]
fn a_late_sail_jump_does_not_park_inside_the_shoal_when_the_thumb_lifts() {
    let (mut g, center) = shoal_at(196, 131, Gear::Sail);
    g.sea.player.pos = pos(94, 130);
    g.sea.player.ready = 20;
    g.direction(2, true);
    for _ in 0..DASH {
        g.scuttle();
    }
    g.direction(2, false);
    assert_ne!(g.sea.player.skim, 0);
    for _ in 0..g.sea.player.skim {
        g.scuttle();
    }
    assert_eq!(g.sea.player.skim, 0);
    let at = g.sea.player.pos;
    let landing = if g.sea.depth(at) >= 4 {
        Effect::Ripple
    } else {
        Effect::Scuff
    };
    assert!(
        g.sea
            .sparks
            .iter()
            .any(|b| b.ttl > 0 && b.effect == landing && b.pos == at)
    );
    assert_eq!(g.sea.player.airtime, 0);
    for _ in 0..60 {
        g.scuttle();
    }
    assert!(world(&g).x - center.x > 28);
    assert!(g.sea.obstruction(g.sea.player.pos, 14).is_none());
}

#[test]
fn a_solid_landmark_cannot_be_crossed_or_pushed_through_on_any_route() {
    for (i, route) in Route::ALL.into_iter().enumerate() {
        for deg in [0, 40, 90, 138, 180, 235, 270, 315] {
            let mut g = game();
            g.trip.route = route;
            g.home.voyages = 2;
            g.home.deck[0] = Some(Gear::Sail);
            g.trip.seed = (i as u32 + 1) * 3807 + deg as u32;
            g.sea = Arena::new(Sea::new((256, 256)), &g.home, &g.trip);
            let dir = Vec2::heading(Fixed::from_int(deg));
            g.steering.direction = dir;
            let start = world(&g);
            let mut last = start;
            for tick in 0..600 {
                g.sea.elapsed = tick;
                g.scuttle();
                let p = g.sea.player.pos;
                let now = world(&g);
                let wall = g.sea.obstruction(p, 14);
                assert!(
                    wall.is_none(),
                    "{route:?} {deg} {tick} at {p:?} in {wall:?}"
                );
                assert!(
                    within(now - last, 3),
                    "{route:?} {deg} gained too much speed {:?}",
                    now - last
                );
                last = now;
            }
            assert!(
                (last - start).dot(dir) > 720,
                "{route:?} {deg} stalled {last:?}"
            );
        }
    }
}

#[test]
fn a_broken_vein_stays_open_after_leaving_and_returning_with_a_full_loot_pool() {
    let mut g = in_channel(Gear::Sail);
    g.sea.rocks.fill(None);
    let vein = g
        .sea
        .coast
        .reefs(256, -2048, 2048, 2048)
        .find(|r| r.kind == ReefKind::Cracked)
        .unwrap();
    let center = vein.base;
    g.sea.pan(center.x.to_int() - 142, center.y.to_int() - 130);
    g.sea.player.pos = pos(100, 130);
    g.sea.loot.fill(Some(Pickup {
        kind: Prize::Chest,
        pos: pos(12, 200),
        ..Default::default()
    }));
    g.sea.player.ready = 20;
    g.direction(2, true);
    for _ in 0..DASH {
        g.scuttle();
    }
    assert_eq!(g.trip.catch, 5);
    assert_eq!(g.sea.loot.iter().flatten().count(), MAX_PICKUPS);
    assert!(g.sea.sparks.iter().any(|b| b.effect == Effect::Shatter));
    for shift in [-643, 643] {
        g.sea.pan(shift, shift);
    }
    let at = center - pos(g.sea.coast.x, g.sea.coast.y);
    assert!(g.sea.obstruction(at, 14).is_none());
}

#[test]
fn escorts_and_the_pet_cannot_shoot_from_inside_a_palm_or_beach() {
    let mut g = in_channel(Gear::Sail);
    g.home.ports = [3, 0, 0];
    g.home.befriended = 3;
    let mut afloat = [0, 0];
    let mut clear = 0;
    for tick in 1..=620 {
        if tick == 330 {
            g.sea.high = true;
        }
        g.time = tick;
        g.sea.elapsed = (tick % 330) as u16;
        g.steering.direction = Vec2::heading(Fixed::from_int((tick as i32 / 95) * 51));
        g.scuttle();
        g.sail_escorts();
        let pet = g.pet();
        assert!(g.sea.obstruction(pet, 7).is_none());
        assert!(g.sea.clear_path(g.sea.player.pos, pet));
        for (i, boat) in g.sea.escorts.into_iter().enumerate() {
            if let Some(at) = boat {
                assert!(g.sea.depth(at) >= 8, "beached at {tick}: {at:?}");
                assert!(g.sea.obstruction(at, 12).is_none());
                afloat[i] += 1;
            }
        }
        if let [Some(a), Some(b)] = g.sea.escorts {
            assert!(!within(a - b, 24), "stacked at {tick}: {a:?} {b:?}");
            clear += 1;
        }
    }
    assert!(afloat.into_iter().all(|n| n > 100));
    assert!(clear > 100);
}

#[test]
fn a_successful_block_protects_the_shell_without_the_damage_flash() {
    for block in [true, false] {
        let mut g = in_channel(Gear::Net);
        g.sea.player.guard = if block { GUARD } else { 0 };
        g.sea.shots[0] = Some(Shot {
            kind: Ammo::Spark,
            pos: g.sea.player.pos,
            ttl: 3,
            ..Default::default()
        });
        g.skirmish();
        assert!(g.sea.player.protection > 0);
        assert_eq!(g.sea.player.flash == 0, block);
        assert_eq!(g.trip.hearts, if block { 3 } else { 2 });
    }
}

#[test]
fn a_boulder_blocks_the_hammer_pulse_and_a_tangential_volley() {
    let mut g = in_channel(Gear::Sail);
    g.home.deck[1] = Some(Gear::Mallet);
    g.sea.player.pos = pos(111, 136);
    g.sea.player.dash = 1;
    g.sea.foes[0] = Some(Enemy {
        hp: 5,
        mode: Move::Stun,
        time: 12,
        pos: pos(149, 136),
        ..Default::default()
    });
    g.skirmish();
    assert_eq!(g.sea.foes[0].unwrap().mode, Move::Stun);
    assert_eq!(g.sea.foes[0].unwrap().hp, 5);
    assert!(!g.sea.clear_path(pos(80, 139), pos(188, 139)));
    assert!(g.sea.clear_path(pos(80, 141), pos(188, 141)));
}

#[test]
fn paired_sweeps_keep_an_escape_lane_and_commit_before_the_hammer_falls() {
    let mut g = start();
    g.trip.leg = 2;
    g.sea.caught = 4;
    g.act(Command::Tide);
    assert_eq!(g.page, Page::Refit);
    g.act(Command::Skip);
    g.sea.boss.locks = 1;
    let warn = |g: &mut Town| {
        g.sea.boss.volley = 57;
        g.octopus();
        assert_eq!(g.sea.boss.wing, 54);
    };
    warn(&mut g);
    assert_eq!(g.strikes().count(), 1);
    g.home.found(Port::Fishery);
    g.home.assist = true;
    warn(&mut g);
    assert_eq!(g.strikes().count(), 1);
    g.home.assist = false;
    for route in Route::ALL {
        g.trip.route = route;
        for size in [(256, 256), (480, 240), (240, 480), (390, 844), (844, 390)] {
            g.resize(size);
            for (x, y) in [(0, 0), (256, 256), (128, 180), (0, 256), (256, 0)] {
                let size = g.sea.size;
                let at = size.edge(size.at(x, y), g.depth_limit(), 18);
                g.sea.player.pos = at;
                warn(&mut g);
                let mut targets = g.strikes();
                assert_eq!(targets.next(), Some(at));
                let other = targets.next().unwrap();
                assert!(!within(at - other, 52));
                assert_eq!(size.edge(other, g.depth_limit(), 18), other);
                assert!(targets.next().is_none());
                g.sea.player.pos = other;
                g.home.assist = true;
                assert_eq!(g.strikes().nth(1), Some(other));
                g.home.assist = false;
            }
        }
    }
    let hp = g.trip.hearts;
    g.sea.player.protection = 0;
    for _ in 0..41 {
        g.octopus();
    }
    assert_eq!(g.trip.hearts, hp);
    g.octopus();
    assert_eq!(g.trip.hearts, hp - 1);
}
