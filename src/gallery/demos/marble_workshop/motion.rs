//! The renderer may visit every strip of a small display separately. Trace
//! once per aim, then reuse those exact points in each clipped paint.
use super::art::{f, rect, xy};
use super::scene::Scene;
use crate::gallery::play::marble_workshop::{Effect, Kind, Page, Phase, Theme, Workshop, offset};
use crate::gallery::play::plane::Vec2;
use crate::prelude::*;
use crate::ui::ComputedRect;
use crate::ui::dirty::{EXACT_DIRTY_REGION_CAPACITY, RegionSet};

type Areas = RegionSet<EXACT_DIRTY_REGION_CAPACITY>;

pub(super) struct Guide {
    points: [Vec2; 80],
    count: usize,
    hit: bool,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            points: [Vec2::default(); 80],
            count: 0,
            hit: false,
        }
    }
}

impl Guide {
    fn trace(g: &Workshop) -> Self {
        let mut guide = Self::default();
        g.guide(|point, hit| {
            if let Some(dest) = guide.points.get_mut(guide.count) {
                *dest = point;
            }
            guide.count += 1;
            guide.hit = hit;
        });
        guide
    }

    pub(super) fn each(&self, g: &Workshop, mut dot: impl FnMut(Vec2, bool)) {
        // A forced first paint can precede PreRender. A longer future
        // trajectory must never lose its contact marker, either.
        if self.count == 0 || self.count > self.points.len() {
            g.guide(dot);
            return;
        }
        for (i, &pos) in self.points[..self.count].iter().enumerate() {
            dot(pos, self.hit && i + 1 == self.count);
        }
    }
}

#[component]
#[derive(Default)]
pub(super) struct Motion {
    revision: Option<u64>,
    previous: Option<Coverage>,
}

struct Coverage {
    page: Page,
    size: (u16, u16),
    phase: core::mem::Discriminant<Phase>,
    camera: Fixed,
    angle: Fixed,
    aiming: bool,
    ready: bool,
    scrolling: bool,
    live: bool,
    reduced: bool,
    impact: u32,
    tracks: u8,
    time: u32,
    area: Rect,
    ambient: Option<Rect>,
    moving: Areas,
}

impl Coverage {
    fn capture(g: &Workshop) -> Self {
        let area = Rect::new(f(128) - g.half, f(256) - g.height, g.half * 2, g.height);
        let mut now = Self {
            page: g.page,
            size: g.viewport,
            phase: core::mem::discriminant(&g.phase),
            camera: g.camera,
            angle: g.angle,
            aiming: g.aiming,
            ready: g.phase == Phase::Ready,
            scrolling: matches!(g.phase, Phase::March(_) | Phase::Climb(_)),
            live: g.live_board(),
            reduced: g.reduced,
            impact: g.impact_id,
            tracks: g.shot.track_mask(),
            time: g.ambient(),
            area,
            ambient: None,
            moving: Areas::new(),
        };
        if g.page != Page::Play {
            return now;
        }
        let mut ambient = |r: Rect| {
            if let Some(a) = r.intersect(&area) {
                now.ambient = Some(now.ambient.map_or(a, |old| old.union(&a)));
            }
        };
        let mut mark = |r: Rect| {
            if let Some(a) = r.intersect(&area) {
                now.moving.insert(a);
            }
        };
        // Flying dust, bubbles, rain and the plankton extend beyond the
        // board. Their frames advance less often than the physics clock.
        match g.run.theme {
            Theme::Windows => ambient(Rect::new(area.x, area.y, area.w, 110)),
            Theme::Theatre | Theme::Pocket | Theme::Magnet | Theme::Ink => {}
            _ => ambient(area),
        }
        let camera = Vec2::new(Fixed::ZERO, g.camera);
        for i in g.level as usize..g.run.floors() as usize {
            let room = &g.rooms[i];
            let origin = offset(i) - camera;
            if room.crossed(room.step) {
                ambient(Rect::new(area.x, origin.y + f(186), area.w, 18));
            }
            for &p in room.parts() {
                if p.hp == 0 {
                    continue;
                }
                let at = origin + room.center(p, g.tick);
                if p.flash > 0 {
                    mark(rect(at, 110, 100));
                }
                if p.objective()
                    || matches!(
                        p.kind,
                        Kind::Lantern | Kind::Warp | Kind::Kicker | Kind::Boost
                    )
                {
                    let side = if p.kind == Kind::Boss { 92 } else { 54 };
                    ambient(rect(at, side, side));
                }
                if p.kind == Kind::Bend {
                    let r = rect(at - xy(16 * p.side(), 32), 60, 92);
                    ambient(r);
                }
                if p.kind == Kind::Gate {
                    mark(rect(at, 112, 112));
                }
                if p.kind == Kind::Hoop {
                    mark(Rect::new(area.x, at.y - f(65), area.w, 95));
                }
            }
        }
        if matches!(g.phase, Phase::Flying | Phase::Return { .. }) {
            let mut flight = rect(g.shot.pos - camera, 18, 18);
            if g.phase == Phase::Flying && !g.reduced {
                for &p in &g.trail {
                    flight = flight.union(&rect(p - camera, 12, 12));
                }
            }
            mark(flight);
            ambient(Rect::new(area.x, area.y, 150, 36));
        }
        if matches!(g.phase, Phase::Load(_)) || g.phase == Phase::Flying && g.shot.age <= 12 {
            mark(rect(g.origin() - camera, 70, 70));
        }
        for fx in g.effects.iter().flatten() {
            let pos = fx.at - camera;
            match fx.kind {
                Effect::Spark | Effect::Flash => mark(rect(pos, 42, 42)),
                Effect::Arc => mark(rect(pos, 18, 18).union(&rect(fx.end - camera, 18, 18))),
                Effect::Star => mark(rect(pos + xy(0, 25), 166, 215)),
                _ => mark(rect(pos, 94, 94)),
            }
        }
        now
    }

    fn same_board(&self, old: &Self) -> bool {
        self.page == Page::Play
            && old.page == Page::Play
            && self.size == old.size
            && self.camera == old.camera
            && self.phase == old.phase
            && self.angle == old.angle
            && self.aiming == old.aiming
            && self.tracks == old.tracks
            && self.impact == old.impact
            && self.reduced == old.reduced
    }
}

#[system(order=PreRender)]
pub(super) fn repaint(
    rows: query!(Entity, mut Scene, ComputedRect, mut Motion),
    commands: commands!(),
) {
    for (entity, mut scene, bounds, mut state) in rows {
        let revision = scene.model.visual_revision();
        if state.revision == Some(revision) {
            continue;
        }
        let now = scene.model.sample(Coverage::capture);
        let old = state.previous.as_ref().filter(|o| now.same_board(o));
        let a = now.area;
        let mut changed = Areas::new();
        if now.ready && now.page == Page::Play && (old.is_none() || now.live) {
            scene.guide = scene.model.sample(Guide::trace);
        }
        if let Some(prev) = old.filter(|_| !now.scrolling) {
            if prev.time != now.time {
                if let Some(r) = now.ambient {
                    changed.insert(r);
                }
                if let Some(r) = prev.ambient {
                    changed.insert(r);
                }
            }
            for &r in prev.moving.as_slice().iter().chain(now.moving.as_slice()) {
                changed.insert(r);
            }
        } else {
            changed.insert(a);
        }
        let b = bounds.0;
        for r in changed.as_slice() {
            let local = Rect::new(
                (r.x - a.x) * b.w / a.w,
                (r.y - a.y) * b.h / a.h,
                r.w * b.w / a.w,
                r.h * b.h / a.h,
            );
            commands.invalidate_local_rect(entity, local.inflate(f(2)));
        }
        state.revision = Some(revision);
        state.previous = Some(now);
    }
}
