use super::motion::Contact;
use super::*;

fn part(game: &Workshop, kind: Kind) -> usize {
    game.rooms[0]
        .parts()
        .iter()
        .position(|p| p.kind == kind)
        .unwrap()
}

fn strike(game: &mut Workshop, kind: Kind, side: Fixed) -> Shot {
    let index = part(game, kind);
    let room = &game.rooms[0];
    let mut shot = game.launch();
    shot.pos = room.center(room.parts()[index], game.tick) + point(0, 9);
    shot.vel = point(0, -4);
    game.strike(
        &mut shot,
        Contact {
            floor: 0,
            index,
            normal: point(0, 1),
            depth: Fixed::ONE,
            along: side,
            close: false,
        },
    );
    shot
}

#[test]
fn shield_damage_is_persistent_and_a_drill_pierces_an_armoured_enemy() {
    for (ball, enhanced, hp) in [
        (Marble::Plain, false, 2),
        (Marble::Iron, false, 1),
        (Marble::Iron, true, 0),
    ] {
        let mut g = stage(Theme::Pocket, 9);
        g.run.rack[0] = ball;
        if enhanced {
            g.run.enhanced = 1 << ball as u8;
        }
        let shot = strike(&mut g, Kind::Target(1), Fixed::ZERO);
        let target = g.rooms[0].parts()[0];
        assert!(!target.shield);
        assert_eq!(target.hp, hp);
        assert_eq!(shot.pierced, ball == Marble::Iron);
        assert_eq!(shot.vel.y.is_negative(), shot.pierced);
    }
}

#[test]
fn the_flame_runs_down_the_rope_and_volt_can_reach_a_second_enemy() {
    for ball in [Marble::Plain, Marble::Ember] {
        let mut g = stage(Theme::Theatre, 1);
        g.run.rack[0] = ball;
        let shot = strike(&mut g, Kind::Lantern, Fixed::ZERO);
        let lit = g.rooms[0]
            .parts()
            .iter()
            .filter(|p| p.kind == Kind::Lantern && p.hp > 0)
            .count();
        assert_eq!(lit, if ball == Marble::Ember { 0 } else { 4 });
        assert_eq!(shot.fire, ball == Marble::Ember);
        if shot.fire {
            assert_eq!(g.rooms[0].targets(), 0);
        }
    }
    for upgraded in [false, true] {
        let mut g = stage(Theme::Theatre, 1);
        g.run.rack[0] = Marble::Volt;
        if upgraded {
            g.run.enhanced = 1 << Marble::Volt as u8;
        }
        let shot = strike(&mut g, Kind::Peg, Fixed::ZERO);
        assert!(shot.voltage);
        assert_eq!(g.rooms[0].targets(), usize::from(!upgraded));
    }
    let mut g = stage(Theme::Forge, 1);
    strike(&mut g, Kind::Coil, Fixed::ZERO);
    assert_eq!(g.rooms[0].targets(), 1);
    // One arc between coils and one to the bat. No return arc over the same wire.
    assert_eq!(
        g.effects
            .iter()
            .flatten()
            .filter(|fx| fx.kind == Effect::Arc)
            .count(),
        2
    );
}

#[test]
fn pad_magnet_thread_and_frame_change_the_next_shot() {
    let mut g = stage(Theme::Pond, 1);
    let i = part(&g, Kind::Pad);
    let p = g.rooms[0].parts()[i];
    strike(&mut g, Kind::Pad, Fixed::ZERO);
    let after = g.rooms[0].parts()[i];
    assert_eq!(p.dy, -after.dy);
    assert_ne!(p.flip, after.flip);
    let mut g = stage(Theme::Magnet, 5);
    assert!(g.rooms[0].parts().iter().any(|p| p.shield));
    strike(&mut g, Kind::Magnet, Fixed::ZERO);
    assert!(!g.rooms[0].parts().iter().any(|p| p.shield));
    let mut g = stage(Theme::Ink, 1);
    strike(&mut g, Kind::Panel, Fixed::ZERO);
    assert_eq!(g.rooms[0].parts()[part(&g, Kind::Panel)].hp, 0);
    let middle = strike(&mut stage(Theme::Pocket, 1), Kind::Thread, Fixed::ZERO);
    let end = strike(&mut stage(Theme::Pocket, 1), Kind::Thread, Fixed::ONE);
    assert!(middle.vel.y < end.vel.y);
    assert!(end.vel.x > middle.vel.x);
}

#[test]
fn shutters_and_the_dragon_have_physical_weak_points() {
    for (theme, n, kind, point_on_face, weak) in [
        (
            Theme::Windows,
            1,
            Kind::Target(1),
            point(0, 14),
            point(18, -14),
        ),
        (Theme::Theatre, 3, Kind::Boss, point(21, 0), point(0, 26)),
    ] {
        let mut g = stage(theme, n);
        let i = part(&g, kind);
        let room = &g.rooms[0];
        let center = room.center(room.parts()[i], g.tick);
        let mut shot = g.launch();
        shot.pos = center + point_on_face;
        let hit = g.collision(&shot, g.tick).unwrap();
        assert_eq!(hit.index, i);
        assert!(!hit.close);
        shot.pos = center + weak;
        let hit = g.collision(&shot, g.tick).unwrap();
        assert_eq!(hit.index, i);
        assert!(hit.close);
        shot.vel = hit.normal * (-f(3));
        g.strike(&mut shot, hit);
        let after = g.rooms[0].parts()[i];
        assert!(!after.shield);
        assert_eq!(after.hp, if theme == Theme::Windows { 0 } else { 2 });
    }
}

#[test]
fn the_jade_hint_follows_the_current_floor_and_disappears_when_broken() {
    let mut g = stage(Theme::Theatre, 9);
    g.act(Command::Pause);
    assert!(!g.menu().jade);
    g.level = 2;
    assert!(g.menu().jade);
    g.act(Command::Select(2));
    assert_eq!(g.page, Page::Guide);
    assert!(g.menu().jade);
    let dragon = g.rooms[2]
        .parts_mut()
        .iter_mut()
        .find(|p| p.kind == Kind::Boss)
        .unwrap();
    dragon.shield = false;
    assert!(!g.menu().jade);
}

#[test]
fn the_record_starts_unlit_and_the_eye_cannot_be_hit_early() {
    let mut g = stage(Theme::Vinyl, 1);
    let boss = part(&g, Kind::Boss);
    let room = &g.rooms[0];
    assert!(room.parts().iter().all(|p| p.kind != Kind::Target(2)));
    let center = room.center(room.parts()[boss], 0);
    let mut shot = g.launch();
    shot.pos = center + point(0, 36);
    assert!(g.collision(&shot, 0).is_none());
    assert_eq!(g.collision(&shot, 180).unwrap().index, part(&g, Kind::Gate));
    strike(&mut g, Kind::Boss, Fixed::ZERO);
    assert_eq!(g.rooms[0].parts()[boss].hp, 1);
    for p in g.rooms[0].parts_mut() {
        p.flash = 0;
        if matches!(p.kind, Kind::Target(_)) {
            p.hp = 0;
        }
    }
    strike(&mut g, Kind::Boss, Fixed::ZERO);
    assert_eq!(g.rooms[0].targets(), 0);
}

#[test]
fn rotating_a_device_keeps_the_ball_on_the_slide() {
    for (theme, kind) in [(Theme::Hotpot, Kind::Roll), (Theme::Flats, Kind::Chute)] {
        let mut g = stage(theme, 1);
        g.fire();
        g.shot = strike(&mut g, kind, Fixed::ZERO);
        for _ in 0..4 {
            g.advance();
        }
        let first = g.shot.ride.unwrap();
        for size in [(480, 320), (240, 320), (390, 844), (256, 256)] {
            g.resize(size);
            let ride = g.shot.ride.unwrap();
            assert_eq!(ride.left, first.left);
            assert_eq!(g.shot.pos, ride.position());
            let room = &g.rooms[0];
            let p = room.parts()[part(&g, kind)];
            let distance = ride.end - room.center(p, g.tick);
            assert!(distance == p.axis() || distance == p.axis() * (-Fixed::ONE));
        }
        assert_eq!(g.shot.ride.unwrap().end, first.end);
        settle(&mut g);
    }
}

#[test]
fn side_tracks_follow_the_aim_around_the_bend_once_per_side() {
    for turn in [-1, 1] {
        let mut g = stage(Theme::Theatre, 1);
        g.angle = f(60 * turn);
        g.aiming = true;
        let mut dots = [Vec2::default(); 50];
        let mut n = 0;
        g.guide(|at, _| {
            dots[n] = at;
            n += 1;
        });
        g.release(false);
        let mut exited = false;
        for i in 1..=78 {
            let ride = g.shot.ride;
            g.advance();
            if i % 2 == 0 && i / 2 <= n {
                assert_eq!(dots[i / 2 - 1], g.shot.pos);
            }
            if let (Some(before), None) = (ride, g.shot.ride) {
                let end = before.end;
                assert_eq!(g.shot.pos, end);
                assert!(g.shot.vel.y.is_negative());
                assert!(n > i / 2);
                exited = true;
                break;
            }
        }
        assert!(exited);
        for &p in g.rooms[0].parts().iter().filter(|p| p.kind == Kind::Bend) {
            assert_eq!(g.shot.track_open(p), p.side() == turn);
            assert!(g.launch().track_open(p));
        }
        settle(&mut g);
        assert!(g.shot.age < motion::MAX_FLIGHT);
    }
}

#[test]
fn rotating_during_the_turn_keeps_the_marble_in_the_groove() {
    let mut g = stage(Theme::Ink, 1);
    g.angle = f(-60);
    g.fire();
    for _ in 0..25 {
        g.advance();
    }
    let before = g.shot.ride.unwrap();
    assert_eq!(before.bend, 1);
    for size in [(480, 320), (390, 844), (240, 320), (256, 256)] {
        g.resize(size);
        let ride = g.shot.ride.unwrap();
        assert_eq!(ride.left, before.left);
        assert_eq!(g.shot.pos, ride.position());
        let track = g.rooms[0].parts()[g.shot.leaving.unwrap().1];
        let mouth = g.rooms[0].center(track, g.tick);
        assert_eq!(ride.end, bend_at(mouth, 1, Fixed::ONE));
        assert!(g.shot.pos.x >= f(128) - g.half + f(motion::BALL));
    }
    assert_eq!(g.shot.ride.unwrap().end, before.end);
    settle(&mut g);
}

#[test]
fn a_breakaway_gives_the_next_shot_a_clear_line() {
    let mut g = stage(Theme::Candy, 1);
    let index = part(&g, Kind::Boost);
    let first = strike(&mut g, Kind::Boost, Fixed::ZERO);
    assert!(first.vel.y < -f(4));
    assert_eq!(g.rooms[0].parts()[index].hp, 0);
    let mut next = g.launch();
    next.pos = g.rooms[0].center(g.rooms[0].parts()[index], 0);
    assert!(g.collision(&next, 0).is_none());
}

#[test]
fn the_opening_layout_keeps_moving_hoops_and_slopes_clear_of_targets() {
    for theme in Theme::ALL {
        for stage_no in [1, 5, 9, 10, 15] {
            let mut g = stage(theme, stage_no);
            for seed in 1..=8_u32 {
                g.run.seed = seed.wrapping_mul(0x89ab_cdef);
                g.start_stage();
                for size in [(256, 256), (240, 320), (480, 320), (640, 280)] {
                    g.resize(size);
                    for room in &g.rooms[..usize::from(g.run.floors())] {
                        for &p in room
                            .parts()
                            .iter()
                            .filter(|p| p.dx != 0 || p.kind == Kind::Hoop)
                        {
                            let steps = if p.kind == Kind::Hoop { 8 } else { 1 };
                            for tick in (0..steps).map(|i| i * 45) {
                                let center = room.center(p, tick);
                                for &q in room.parts().iter().filter(|p| p.objective()) {
                                    let (d, _) = p.closest(room.center(q, tick) - center);
                                    let r = f(i32::from(p.r + q.r));
                                    assert!(
                                        d.dot(d) >= r * r,
                                        "{theme:?} {stage_no} {size:?} {p:?} overlaps {q:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_first_row_does_not_intercept_aims_at_the_opening_mechanisms() {
    // Aim at the actual layout. A tiny pin in front of a ramp can
    // otherwise return the shot before it even reaches the ramp.
    for theme in Theme::ALL {
        if theme == Theme::Vinyl {
            continue; // The moving gate takes the place of the lower pair.
        }
        let mut g = stage(theme, 1);
        for size in [
            (240, 240),
            (256, 256),
            (320, 240),
            (240, 320),
            (480, 320),
            (390, 844),
            (900, 320),
        ] {
            g.resize(size);
            let mut sides = 0;
            for i in 0..g.rooms[0].fixed_parts().len() {
                let p = g.rooms[0].parts()[i];
                if !(140..=160).contains(&p.y) || (p.x - 128).abs() < 35 || p.kind == Kind::Peg {
                    continue;
                }
                let pt = g.rooms[0].center(p, 0);
                g.aim(Vec2::new(
                    Fixed::HALF + (pt.x - f(128)) / (g.half * 2),
                    Fixed::ONE - (f(256) - pt.y) / g.height,
                ));
                let mut shot = g.launch();
                let first = (1..=70).find_map(|tick| {
                    g.advance_shot(&mut shot, tick);
                    g.collision(&shot, tick)
                });
                assert_eq!(first.map(|h| h.index), Some(i), "{theme:?} {size:?} {p:?}");
                sides |= if p.x < 128 { 1 } else { 2 };
            }
            assert_eq!(sides, 3, "{theme:?}");
        }
    }
}
