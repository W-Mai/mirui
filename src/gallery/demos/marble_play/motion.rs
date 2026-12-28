//! Invalidate the old and new extents of moving parts. Each board keeps its
//! own coverage so two views can show the same game at different sizes.
use super::board::{MarbleBoard, beat_x, compass_x, floor_y, selection_width};
use crate::core::model::{ModelHandle, with_model_read_only};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::marble::ORIGIN_Y;
use crate::gallery::play::marble::{MAX_BALLS, MAX_PADS, MarbleModel, PALETTE, Page, Vec2};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;
use crate::ui::dirty::{EXACT_DIRTY_REGION_CAPACITY, RegionSet};

// A tap often changes only two selection marks. Tracking the unlit pad
// separately keeps taps and dragging from invalidating the entire field.
#[derive(Clone, Copy, PartialEq)]
struct PadFace {
    area: Rect,
    color: u32,
    mark: u8,
}

#[derive(Default)]
struct Motion {
    marbles: [Option<Rect>; MAX_BALLS],
    pads: [Option<PadFace>; MAX_PADS],
    effects: [Option<Rect>; PALETTE.len()],
    beat: usize,
    flash: bool,
    tilt: Vec2,
    target: Vec2,
}

#[crate::component]
#[derive(Default)]
pub(super) struct BoardDamage {
    previous: Motion,
    revision: Option<u64>,
}

fn bounds(at: Vec2, margin: impl Into<Fixed>) -> Rect {
    let margin = margin.into();
    Rect::new(
        at.x.to_fixed() - margin,
        at.y.to_fixed() - Fixed::from_int(ORIGIN_Y) - margin,
        margin * 2,
        margin * 2,
    )
}

fn both(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(&b)),
        _ => a.or(b),
    }
}

impl Motion {
    fn capture(model: &MarbleModel) -> Self {
        let marbles = core::array::from_fn(|i| {
            let ball = model.balls[i].as_ref()?;
            let mut area = bounds(ball.pos, 9);
            if model.trails {
                for at in &ball.trail[..ball.trail_len] {
                    area = area.union(&bounds(*at, 3));
                }
            }
            Some(area)
        });
        let pads = core::array::from_fn(|i| {
            let pad = model.pads[i].as_ref()?;
            let margin = pad.radius.to_fixed() + Fixed::from_int(9);
            Some(PadFace {
                area: bounds(pad.pos, margin),
                color: pad.color,
                mark: if i == model.selected {
                    selection_width(pad.id)
                } else {
                    0
                },
            })
        });
        // A pad, its waves and its sparks retain the same colour. Grouping
        // by colour bounds the number of regions even when several waves
        // overlap. Pads with a shared colour safely repaint a larger area.
        let mut effects = [None; PALETTE.len()];
        let mut add = |color, area| {
            let i = PALETTE
                .iter()
                .position(|&c| c == color)
                .expect("effect palette");
            effects[i] = both(effects[i], Some(area));
        };
        for pad in model
            .pads
            .iter()
            .flatten()
            .filter(|p| model.feedback && p.pulse.is_positive())
        {
            add(pad.color, bounds(pad.pos, pad.radius.to_int() as i32 + 9));
        }
        for ring in model.rings.iter().flatten() {
            add(
                ring.color,
                bounds(ring.pos, ring.radius.to_int() as i32 + 3),
            );
        }
        for particle in model.particles.iter().flatten() {
            add(particle.color, bounds(particle.pos, 3));
        }
        Self {
            marbles,
            pads,
            effects,
            beat: model.transport_beat(),
            flash: model.flash.is_positive(),
            tilt: model.tilt,
            target: model.target,
        }
    }
}

#[mirui_macros::system(order = PreRender)]
pub(super) fn marble_damage_system(
    boards: query!(Entity, MarbleBoard, ComputedRect, mut BoardDamage),
    commands: commands!(),
) {
    for (entity, board, rect, mut damage) in boards {
        let revision = board.model.visual_revision();
        if damage.revision == Some(revision)
            || !matches!(board.model.page(), Page::Play | Page::Edit)
        {
            continue;
        }
        let (now, field) = with_model_read_only(|| {
            board
                .model
                .read(|model| (Motion::capture(model), model.field))
        });
        let fit = fit_logical_canvas(
            Rect::new(0, 0, rect.0.w, rect.0.h),
            Transform::IDENTITY,
            field.width,
            field.height,
        );
        // Clip expanding waves before submission. Filling this fixed set here
        // bounds deferred command storage even when every pad is active.
        let mut areas = RegionSet::<EXACT_DIRTY_REGION_CAPACITY>::new();
        let visible = Rect::new(0, 0, field.width, field.height);
        let mut mark = |area: Rect| {
            if let Some(local) = area.intersect(&visible) {
                areas.insert(local);
            }
        };
        if damage.revision.is_none() {
            mark(visible);
        } else {
            let old = &damage.previous;
            for slot in 0..MAX_BALLS {
                if let Some(area) = both(old.marbles[slot], now.marbles[slot]) {
                    mark(area);
                }
            }
            for (a, b) in old.pads.iter().zip(&now.pads) {
                if a != b {
                    for pad in a.iter().chain(b) {
                        mark(pad.area);
                    }
                }
            }
            for (a, b) in old.effects.iter().zip(now.effects) {
                if let Some(area) = both(*a, b) {
                    mark(area);
                }
            }
            if old.flash || now.flash {
                mark(Rect::new(28, floor_y(field) - 2, field.width - 56, 6));
            }
            if old.beat != now.beat {
                mark(Rect::new(beat_x(field) - 4, 6, 114, 8));
            }
            if old.tilt != now.tilt || old.target != now.target {
                mark(Rect::new(compass_x(field) - 17, 1, 34, 34));
            }
        }
        for area in areas.as_slice() {
            commands.invalidate_local_rect(entity, fit.apply_rect_bbox(*area));
        }
        damage.previous = now;
        damage.revision = Some(revision);
    }
}
