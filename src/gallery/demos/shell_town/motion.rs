//! Retain only the previous frame's moving bounds, including objects that
//! leave the screen. Static coastlines are replayed inside the damage clip.
use super::art::xy;
use super::layout::layout;
use super::scene::Scene;
use crate::gallery::play::shell_town::{
    Ammo, Board, Cast, Move, Page, Prize, RISE, ReefKind, Town, Weather,
};
use crate::prelude::*;
use crate::ui::ComputedRect;
use crate::ui::dirty::{EXACT_DIRTY_REGION_CAPACITY, RegionSet};

type Areas = RegionSet<EXACT_DIRTY_REGION_CAPACITY>;

#[component]
#[derive(Default)]
pub(super) struct Motion {
    revision: Option<u64>,
    previous: Option<Coverage>,
}

struct Coverage {
    areas: Areas,
    page: Page,
    viewport: (u16, u16),
    high: bool,
    fishing: Option<(u8, bool)>,
    origin: (i32, i32),
    width: i32,
    height: i32,
}

impl Coverage {
    fn capture(g: &Town) -> Self {
        let sea = &g.sea;
        let l = layout(g.viewport);
        let (w, h) = if g.page == Page::Sea {
            (sea.size.width, sea.size.height)
        } else {
            (l.w, l.h)
        };
        let mut now = Self {
            areas: Areas::new(),
            page: g.page,
            viewport: g.viewport,
            high: sea.high,
            fishing: match &g.pier.board {
                Board::Rod(f) => Some((f.spot, f.stage == Cast::Ready)),
                _ => None,
            },
            origin: (sea.coast.x, sea.coast.y),
            width: w,
            height: h,
        };
        let visible = Rect::new(0, 0, w, h);
        let mut mark = |x: i32, y: i32, width: i32, height: i32| {
            if let Some(r) = visible.intersect(&Rect::new(x, y, width, height)) {
                now.areas.insert(r);
            }
        };
        if g.page.outfitting() {
            let sheet = l.panel(g.page);
            if sheet.x > 0 {
                mark(0, 0, sheet.x, h);
            } else if sheet.y - l.top >= 36 {
                mark(0, l.top, w, sheet.y - l.top);
            }
            if matches!(g.page, Page::Hold | Page::Loadout) {
                mark(sheet.x, sheet.y, sheet.width, sheet.height);
            }
            return now;
        }
        if g.page.postcard() {
            let frame = l.postcard(g.menu());
            mark(frame.x, frame.y, frame.width, frame.height);
            return now;
        }
        if let (Page::Pastime, Board::Rod(f)) = (g.page, &g.pier.board) {
            super::angling::moving_water(g, l, f, mark);
            return now;
        }
        if let (Page::Pastime, Board::Shells(board)) = (g.page, &g.pier.board) {
            super::tray::moving_tiles(g, l, board, mark);
            return now;
        }
        match g.page {
            Page::Forge | Page::Fleet | Page::Found | Page::Pier => {
                let (x, y, w, h) = l.preview(g.page);
                mark(x, y, w, h);
                return now;
            }
            Page::Sea => {}
            _ => {
                mark(0, 0, w, h);
                return now;
            }
        }
        // On busy tides the current and spray can reach every strip.
        // Avoid paying for many small clips on top of a full-screen transfer.
        if sea.weather == Weather::Current
            || (sea.high && sea.elapsed <= RISE)
            || sea.foes.iter().flatten().count() + sea.shots.iter().flatten().count() > 9
        {
            mark(0, 0, w, h);
            return now;
        }
        let (x, y) = xy(sea.player.pos);
        mark(x - 46, y - 99, 92, 134);
        if sea.skills.chase.visible() {
            let (x, y) = xy(sea.skills.chase.at);
            mark(x - 20, y - 24, 40, 44);
        }
        for (i, s) in sea.skills.sides.iter().enumerate() {
            let fx = &s.effect;
            if fx.life == 0 {
                continue;
            }
            use crate::gallery::play::shell_town::Tool;
            let (x, y) = xy(fx.origin);
            match g.outfit.active[i].tool {
                Some(Tool::Oil) => {
                    for q in fx.targets() {
                        let (x, y) = xy(q);
                        mark(x - 19, y - 29, 38, 49);
                    }
                }
                Some(Tool::Barbs) => mark(x - 44, y - 44, 88, 88),
                Some(Tool::Raft) => mark(x - 38, y - 39, 76, 78),
                Some(Tool::Whistle) => {
                    for k in 0..usize::from(fx.count) {
                        let (x, y) = xy(fx.school(k, fx.age));
                        mark(x - 33, y - 36, 66, 68);
                    }
                }
                _ => {
                    let (mut a, mut b, mut c, mut d) = (x, y, x, y);
                    for q in fx.targets() {
                        let (x, y) = xy(q);
                        a = a.min(x);
                        b = b.min(y);
                        c = c.max(x);
                        d = d.max(y);
                    }
                    mark(a - 14, b - 19, c - a + 28, d - b + 33);
                }
            }
        }
        if let Some((pad, _)) = g.pad() {
            let (x, y) = xy(pad);
            mark(x - 30, y - 30, 60, 60);
        }
        for at in sea.escorts.iter().flatten() {
            let (x, y) = xy(*at);
            mark(x - 21, y - 32, 42, 48);
        }
        if g.roaming() {
            // Most of an outcrop never moves. Invalidate its little band of
            // spray, plus the canopy only while it fades above the shell.
            let terrain = |x: i32,
                           y: i32,
                           s: i32,
                           kind: ReefKind,
                           mark: &mut dyn FnMut(i32, i32, i32, i32)| {
                if kind == ReefKind::Shoal {
                    mark(x - 21, y - 14, 42, 30);
                } else if super::layers::cover(g, x, y, s) < 255 {
                    mark(x - s / 2 - 2, y - s, s + 4, s + s / 4 + 2);
                } else {
                    mark(x - s / 2 - 2, y - s / 10 - 5, s + 4, s / 5 + 12);
                }
            };
            for at in sea.rocks.iter().flatten() {
                let (x, y) = xy(*at);
                terrain(x, y, 27, ReefKind::Cracked, &mut mark);
            }
            for reef in sea.coast.reefs(-44, -76, w + 44, h + 76) {
                let (x, y) = xy(reef.base);
                terrain(x, y, reef.side, reef.kind, &mut mark);
                if let Some((_, at)) = reef.cache {
                    let (x, y) = xy(at);
                    mark(x - 20, y - 36, 40, 52);
                }
            }
            if let Some((x, y, _, _)) = super::shoreline::distress(g) {
                mark(x - 19, y - 19, 39, 39);
            }
            super::shoreline::drift(g, |sprite, x, y, side, _| {
                let r = if sprite.is_none() {
                    5
                } else {
                    (side + 1) / 2 + 6
                };
                let h = if sprite.is_some_and(|id| id >= 14) {
                    r + 26
                } else {
                    r * 2
                };
                mark(x - r, y - r, r * 2, h);
            });
        } else {
            for i in 0..10 {
                if g.frame_time().wrapping_add(i * 41) % 107 < 27 {
                    mark(
                        (37 + 73 * i as i32) % w - 5,
                        21 + (87 + 51 * i as i32) % (h - 26),
                        11,
                        11,
                    );
                }
            }
            let (x, y) = xy(sea.kraken());
            mark(x - 106, y - 67, 212, 125);
        }
        if sea.boss.wing > 0 {
            for at in g.strikes() {
                let (x, y) = xy(at);
                mark(x - 28, y - 37, 56, 66);
            }
        } else if sea.high && sea.weather == Weather::Squall && sea.elapsed % 291 >= 232 {
            let (x, y) = xy(sea.boss.sweep);
            mark(x - 28, y - 37, 56, 66);
        }
        for loot in sea.loot.iter().flatten() {
            let (x, y) = xy(loot.pos);
            let height = if loot.kind == Prize::Sailor { 36 } else { 25 };
            mark(x - 16, y - height, 32, height + 16);
        }
        for foe in sea.foes.iter().flatten() {
            let (x, y) = xy(foe.pos);
            let r = if foe.mode == Move::Warn {
                56
            } else if foe.rush != 0 {
                29
            } else {
                25
            };
            mark(x - r, y - r - 8, r * 2 + 1, r * 2 + 9);
        }
        for shot in sea.shots.iter().flatten() {
            let (x, y) = xy(shot.pos);
            let lift = if shot.kind == Ammo::Spine {
                i32::from(shot.ttl.saturating_sub(84)) * 4
            } else {
                0
            };
            let (dx, dy) = xy(shot.velocity * Fixed::from_int(4));
            mark(
                x - dx.max(0) - 14,
                y - lift - dy.max(0) - 14,
                28 + dx.abs(),
                28 + dy.abs(),
            );
        }
        for puff in &sea.sparks {
            if puff.ttl > 0 {
                let (x, y) = xy(puff.pos);
                mark(x - 42, y - 51, 84, 83);
            }
        }
        now
    }
}

#[system(order=PreRender)]
pub(super) fn repaint_sea(
    rows: query!(Entity, Scene, ComputedRect, mut Motion),
    commands: commands!(),
) {
    for (entity, scene, rect, mut motion) in rows {
        let revision = scene.model.visual_revision();
        if motion.revision == Some(revision) {
            continue;
        }
        let now = scene.model.sample(Coverage::capture);
        let mut changed = Areas::new();
        if let Some(old) = motion.previous.as_ref().filter(|old| {
            old.viewport == now.viewport
                && old.page == now.page
                && old.high == now.high
                && old.fishing == now.fishing
                && old.origin == now.origin
        }) {
            for &area in old.areas.as_slice().iter().chain(now.areas.as_slice()) {
                changed.insert(area);
            }
        } else {
            changed.insert(Rect::new(0, 0, now.width, now.height));
        }
        for area in changed.as_slice() {
            let r = rect.0;
            let local = Rect::new(
                r.w * area.x / now.width,
                r.h * area.y / now.height,
                r.w * area.w / now.width,
                r.h * area.h / now.height,
            );
            commands.invalidate_local_rect(entity, local.inflate(Fixed::from_int(2)));
        }
        motion.revision = Some(revision);
        motion.previous = Some(now);
    }
}
