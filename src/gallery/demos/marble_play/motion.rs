//! Invalidate the old and new extents of moving parts. Each board keeps its
//! own coverage so two views can show the same game at different sizes.
use super::board::{MarbleBoard, compass_x};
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
    selected: Option<u32>,
    held: bool,
}

#[derive(Default)]
struct Motion {
    marbles: [Option<Rect>; MAX_BALLS],
    pads: [Option<PadFace>; MAX_PADS],
    effects: [Option<Rect>; PALETTE.len()],
    notes: [Option<Rect>; PALETTE.len()],
    running: bool,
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
            let radius = model.field.ball_radius().to_fixed();
            let mut area = bounds(ball.pos, radius * 7 / 4 + Fixed::ONE);
            area.y += radius / 2;
            if model.trails {
                for at in &ball.trail[..ball.trail_len] {
                    area = area.union(&bounds(*at, radius * 3 / 4 + Fixed::from_int(2)));
                }
            }
            Some(area)
        });
        let pad_bounds = |p: &crate::gallery::play::marble::Pad| {
            let radius = (p.radius * model.field.unit).to_fixed();
            let mut area = bounds(p.pos, radius * 3 / 2 + Fixed::from_int(2));
            area.h += radius / 3;
            area
        };
        let pads = core::array::from_fn(|i| {
            let pad = model.pads[i].as_ref()?;
            Some(PadFace {
                area: pad_bounds(pad),
                held: model.held_pad() == Some(i),
                color: pad.color,
                selected: (model.page == Page::Edit && i == model.selected).then_some(pad.id),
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
            .filter(|p| model.feedback && p.pulse > crate::types::Fixed64::from_ratio(1, 10))
        {
            add(
                pad.color,
                bounds(
                    pad.pos,
                    (pad.radius * model.field.unit).to_fixed() * 11 / 10 + Fixed::from_int(2),
                ),
            );
        }
        for ring in model.rings.iter().flatten() {
            add(
                ring.color,
                bounds(ring.pos, ring.radius.to_int() as i32 + 3),
            );
        }
        // Keep airborne notes separate from the pad after the wave
        // recedes, rather than redrawing all the space between them.
        let mut notes = [None; PALETTE.len()];
        for particle in model.particles.iter().flatten() {
            let i = PALETTE
                .iter()
                .position(|&c| c == particle.color)
                .expect("note palette");
            let size = model.field.unit.to_fixed() * if particle.kind < 2 { 4 } else { 2 };
            notes[i] = both(notes[i], Some(bounds(particle.pos, size + Fixed::ONE)));
        }
        Self {
            marbles,
            pads,
            effects,
            notes,
            running: model.running(),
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
                if !old.running && !now.running && old.marbles[slot] == now.marbles[slot] {
                    continue;
                }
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
            for (a, b) in old
                .effects
                .iter()
                .chain(&old.notes)
                .zip(now.effects.into_iter().chain(now.notes))
            {
                if let Some(area) = both(*a, b) {
                    mark(area);
                }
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
