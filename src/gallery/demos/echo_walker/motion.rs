//! Sample only five moving actors: the walker, three echoes and one tape.
//! Opening a new room or ending a rewind changes the whole route.
use super::actor::{Actor, echo_at, replay_at, walker_at};
use super::render::map_box;
use super::state::EchoSurface;
use crate::core::model::ModelHandle;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::centered;
use crate::gallery::play::echo::{EchoModel, MAX_GHOSTS};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

struct Pose {
    intro: Fixed,
    rewinding: bool,
    actors: [Option<Actor>; MAX_GHOSTS + 2],
    side: i32,
}

impl Pose {
    fn sample(model: &EchoModel) -> Self {
        let map = map_box(model);
        let mut actors = [None; MAX_GHOSTS + 2];
        actors[0] = Some(walker_at(model, map));
        actors[1] = replay_at(model, map);
        for i in 0..usize::from(model.ghost_count()) {
            actors[2 + i] = Some(echo_at(model, map, i));
        }
        Self {
            intro: model.intro(),
            rewinding: model.rewinding().is_some(),
            actors,
            side: map.size * 7 / 6 + 4,
        }
    }
}

#[component]
#[derive(Default)]
pub(super) struct EchoDamage {
    last: Option<Pose>,
    revision: Option<u64>,
}

#[system(order = PreRender)]
pub(super) fn echo_damage(
    boards: query!(Entity, EchoSurface, ComputedRect, mut EchoDamage),
    commands: commands!(),
) {
    for (entity, surface, rect, mut tracker) in boards {
        let revision = surface.model.visual_revision();
        if tracker.revision == Some(revision) {
            continue;
        }
        tracker.revision = Some(revision);
        let now = ModelHandle::read(&surface.model, Pose::sample);
        let fit = fit_logical_canvas(
            Rect::new(0, 0, rect.0.w, rect.0.h),
            Transform::IDENTITY,
            480,
            320,
        );
        // A host can paint the initial scene before the first animation
        // tick. In that case the first sampled entrance is already moving.
        if let Some(previous) = &tracker.last
            && previous.intro == now.intro
            && previous.rewinding == now.rewinding
        {
            for (from, to) in previous.actors.iter().copied().zip(now.actors) {
                if let (Some(a), Some(b)) = (from, to)
                    && a != b
                {
                    let area = centered(a.center, previous.side, previous.side)
                        .union(&centered(b.center, now.side, now.side));
                    commands.invalidate_local_rect(entity, fit.apply_rect_bbox(area));
                }
            }
        } else {
            commands.invalidate_local_rect(entity, fit.apply_rect_bbox(Rect::new(0, 27, 480, 261)));
        }
        tracker.last = Some(now);
    }
}
