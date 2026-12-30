use super::*;
mod contacts;
mod progress;

fn stage(theme: Theme, n: u32) -> Workshop {
    let mut w = Workshop::new((256, 256));
    w.run = Run::new(theme, 0x756e_8a31, 0, false);
    w.run.stage = n;
    w.start_stage();
    w
}

fn settle(g: &mut Workshop) {
    for _ in 0..1100 {
        if g.phase == Phase::Ready || g.page != Page::Play {
            return;
        }
        g.advance();
    }
    panic!(
        "stalled {:?} {} {:?} {:?}",
        g.run.theme, g.run.stage, g.phase, g.shot
    );
}

#[test]
fn releases_during_flight_or_return_are_not_buffered() {
    let mut w = stage(Theme::Theatre, 1);
    w.angle = f(79);
    w.fire();
    let mut returning = false;
    for _ in 0..1000 {
        if w.phase == Phase::Ready {
            break;
        }
        returning |= matches!(w.phase, Phase::Return { .. });
        let before = w.phase;
        w.aim(Vec2::new(Fixed::HALF, Fixed::HALF));
        w.release(false);
        assert_eq!(w.phase, before);
        w.advance();
    }
    assert!(returning);
    assert_eq!(w.phase, Phase::Ready);
    w.advance();
    assert_eq!(w.phase, Phase::Ready);
    assert_eq!(w.angle, Fixed::ZERO);
}

#[test]
fn progression_preserves_loadout_across_routes() {
    let mut w = stage(Theme::Pocket, 1);
    for n in 1..=36 {
        assert_eq!(w.run.capacity(), ((n + 1) / 2).min(5) as u8);
        assert_eq!(w.run.floors(), ((n + 3) / 4).min(3) as u8);
        w.upgrade(Choice::Load(Marble::Iron), 0);
        if n % 3 == 0 {
            assert_eq!(w.page, Page::Next);
            let slot = w.focus;
            w.act(Command::Select(slot));
            assert_eq!(w.page, Page::Play);
            assert_eq!(w.run.theme, Theme::ALL[slot as usize]);
        }
        assert_eq!(w.current(), Marble::Iron);
        assert_eq!(w.run.stage, n + 1);
    }
}

#[test]
fn next_floor_waits_for_the_track_and_skips_cleared_floors() {
    let mut g = stage(Theme::Forge, 9);
    for room in &mut g.rooms[..2] {
        for p in room.parts_mut() {
            p.hp = 0;
        }
    }
    g.fire();
    g.advance();
    assert_eq!(g.level, 0);
    settle(&mut g);
    assert_eq!(g.level, 2);
    assert_eq!(g.camera, offset(2).y);
    assert_eq!(g.spent, 0);
    assert_eq!(g.rooms[2].drop, Fixed::ZERO);
}

#[test]
fn pause_and_resize_do_not_queue_releases() {
    let mut g = stage(Theme::Candy, 3);
    g.aim(Vec2::default());
    g.resize((240, 320));
    g.release(false);
    assert_eq!(g.phase, Phase::Ready);
    g.act(Command::Confirm);
    g.advance_ms(40, false);
    let pos = g.shot.pos;
    g.visibility(false);
    g.advance_ms(150, false);
    g.visibility(true);
    g.advance_ms(150, false);
    assert_eq!(g.shot.pos, pos);
    assert_eq!(g.page, Page::Pause);
    g.act(Command::Back);
    settle(&mut g);
    assert_eq!(g.spent, 1);
    assert_eq!(g.rooms[0].drop, Fixed::ZERO);
}

#[test]
fn all_boards_have_finite_shots_and_prediction_matches_first_contact() {
    for t in Theme::ALL {
        for n in [1, 5, 9, 24] {
            for a in (-80..=80).step_by(8) {
                let mut w = stage(t, n);
                w.angle = f(a);
                w.aiming = true;
                let mut nodes = [Vec2::default(); 78];
                let mut count = 0;
                w.guide(|pos, _| {
                    nodes[count] = pos;
                    count += 1;
                });
                w.fire();
                for i in 1..=78 {
                    let mut shadow = w.shot;
                    let wall = w.advance_shot(&mut shadow, w.tick + 1);
                    let hit = w.collision(&shadow, w.tick + 1).is_some();
                    w.advance();
                    if wall || hit || w.phase != Phase::Flying {
                        break;
                    }
                    if i % 2 == 0 {
                        assert_eq!(nodes[i / 2 - 1], w.shot.pos);
                    }
                }
                settle(&mut w);
                assert!(w.shot.age < motion::MAX_FLIGHT, "{t:?} stage {n} angle {a}");
            }
        }
    }
}

#[test]
fn opening_angles_reach_the_table_in_every_chapter() {
    // Low shots should still find the outer feeds. Straight shots should
    // be able to get past the new rows and actually damage a target.
    for theme in Theme::ALL {
        let mut engaged = 0;
        let mut damage = 0;
        for a in (-72..=72).step_by(3) {
            let mut g = stage(theme, 1);
            let room = &g.rooms[0];
            let remaining = room.targets();
            g.angle = f(a);
            g.fire();
            let mut hit = false;
            while g.phase == Phase::Flying {
                g.advance();
                hit |= g.rooms[0].parts().iter().any(|p| p.flash > 0);
            }
            assert!(g.shot.age < motion::MAX_FLIGHT);
            engaged += i32::from(hit);
            damage += i32::from(g.rooms[0].targets() < remaining);
        }
        assert!(engaged >= 45, "{theme:?} engaged {engaged} / 49");
        assert!(damage > 0, "{theme:?} has no opening to a target");
    }
}

#[test]
fn all_in_play_parts_fit_in_a_fixed_budget() {
    for t in Theme::ALL {
        for n in [1, 3, 5, 6, 9, 15, 30] {
            let mut g = stage(t, n);
            for seed in 1..=18 {
                g.run.seed = (seed as u32).wrapping_mul(0x89abcdef);
                g.start_stage();
                for size in [
                    (256, 256),
                    (320, 240),
                    (480, 320),
                    (390, 844),
                    (900, 320),
                    (256, 684),
                ] {
                    g.resize(size);
                    for room in &g.rooms[..g.run.floors() as usize] {
                        assert!(room.targets() >= 2);
                        assert!(!room.crossed(room.step));
                        assert!(room.fixed_parts().len() <= board::PARTS);
                        assert_eq!(
                            room.fixed_parts()
                                .iter()
                                .filter(|p| p.kind == Kind::Bend)
                                .count(),
                            2
                        );
                        for &p in &room.parts()[room.fixed_parts().len()..] {
                            assert_eq!(p.kind, Kind::Rebound);
                            assert!((p.position().x - f(128)).abs() + f(p.r.into()) <= g.half);
                        }
                    }
                }
            }
        }
    }
    assert!(core::mem::size_of::<Workshop>() < 4096);
}

#[cfg(feature = "persistence")]
#[test]
fn restore_recreates_the_last_settled_board_and_validates_the_payload() {
    let mut g = stage(Theme::Pond, 9);
    g.run.rack[0] = Marble::Ember;
    g.angle = f(-29);
    g.fire();
    settle(&mut g);
    let b = g.checkpoint.0;
    let saved = Checkpoint::decode(&b).unwrap();
    let mut other = Workshop::new((480, 320));
    other.restore(saved);
    assert_eq!(other.run, g.run);
    assert_eq!(other.spent, g.spent);
    assert_eq!(other.angle, g.angle);
    assert_eq!(other.viewport, (480, 320));
    assert_eq!(Checkpoint::capture(&other).0, b);
    for i in 0..b.len() {
        let mut bytes = b;
        bytes[i] ^= 8;
        assert!(Checkpoint::decode(&bytes).is_none());
    }
    assert!(Checkpoint::decode(&b[..b.len() - 1]).is_none());
}
