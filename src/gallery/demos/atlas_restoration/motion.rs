//! One exposure per cell. A drag may light several stars on different beats.
//! Clue sweeps follow the *runs*, without looking up the solution.
use super::geometry::{BoardGeometry, board_geometry};
use super::state::PictureSurface;
use crate::core::model::ModelHandle;
use crate::ecs::DeltaTimeMs;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::expeditions::ExpeditionModal;
use crate::gallery::play::picture::{PackedPicture, PictureCell, PictureModel};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

const INK: u8 = 168;
const SCAN: u16 = 360;

/// A heading is kept per cell so turning into another row never changes
/// the motion of a star that was already travelling.
#[derive(Clone, Copy, Default)]
struct Heading(u8);
impl Heading {
    fn between(last: u8, next: u8, size: u8) -> Self {
        let dx = next % size;
        let dy = next / size;
        Self(
            u8::from(dx > last % size)
                | (u8::from(dx < last % size) << 1)
                | (u8::from(dy > last / size) << 2)
                | (u8::from(dy < last / size) << 3),
        )
    }

    fn vector(self) -> (i32, i32) {
        let bit = |n: u8| i32::from((self.0 >> n) & 1);
        (bit(0) - bit(1), bit(2) - bit(3))
    }
}

#[derive(Clone, Copy, Default)]
struct Stroke {
    left: u8,
    heading: Heading,
}

#[derive(Default)]
pub(super) struct Exposure {
    level: Option<u8>,
    picture: PackedPicture,
    matches: u32,
    revision: Option<u64>,
    cells: [[Stroke; 10]; 10],
    tip: Option<u8>,
    reverse: u32,
    lines: [[u16; 10]; 2],
    region: Option<BoardGeometry>,
}

impl Exposure {
    pub(super) fn sample(&mut self, model: &PictureModel) {
        let reset =
            self.level != Some(model.level_index()) || model.modal() != ExpeditionModal::None;
        let size = model.level().size();
        self.level = Some(model.level_index());
        if reset {
            self.cells.fill([Stroke::default(); 10]);
            self.reverse = 0;
            self.tip = None;
            self.lines.fill([0; 10]);
            self.region = None;
        }
        let cursor = model.cursor();
        let heading = self.tip.map_or(Heading::default(), |from| {
            Heading::between(from, cursor, size)
        });
        let erase = self.tip.is_some() || model.stroke_active();
        self.tip = model.stroke_active().then_some(cursor);
        let mut changed = false;
        for id in 0..size * size {
            let mark = model.cell(id);
            if mark == self.picture.get(id) {
                continue;
            }
            self.picture.set(id, mark);
            if !reset {
                // A fast swipe can cross a whole row within one input sample.
                // Lead with the cells the finger passed first, up to 84 ms.
                let behind = (id % size)
                    .abs_diff(cursor % size)
                    .max((id / size).abs_diff(cursor / size));
                let left = if mark == PictureCell::Unknown && !erase {
                    0
                } else if heading.0 == 0 {
                    INK
                } else {
                    INK - (behind * 12).min(INK / 2)
                };
                self.cells[usize::from(id / size)][usize::from(id % size)] =
                    Stroke { left, heading };
            }
            changed = true;
        }
        if !changed && !reset {
            return;
        }
        let matched = model.matched_lines();
        if !reset {
            for (axis, group) in self.lines.iter_mut().enumerate() {
                for (line, remaining) in group.iter_mut().enumerate() {
                    let bit = 1 << (16 * axis + line);
                    if matched & bit == 0 {
                        *remaining = 0;
                    } else if self.matches & bit == 0 {
                        *remaining = SCAN;
                        let (dx, dy) = heading.vector();
                        if [dx, dy][axis] < 0 {
                            self.reverse |= bit;
                        } else {
                            self.reverse &= !bit;
                        }
                    }
                }
            }
            self.region = Some(board_geometry(model));
        }
        self.matches = matched;
    }

    /// Clock is in milliseconds, independent of the panel refresh rate.
    pub(super) fn ink(&self, x: usize, y: usize) -> i32 {
        i32::from(self.cells[y][x].left) * 100 / i32::from(INK)
    }

    pub(super) fn direction(&self, x: usize, y: usize) -> (i32, i32) {
        let stroke = self.cells[y][x];
        if stroke.left == 0 {
            (0, 0)
        } else {
            stroke.heading.vector()
        }
    }

    pub(super) fn reversed(&self, axis: usize, index: usize) -> bool {
        self.reverse & (1 << (axis * 16 + index)) != 0
    }

    /// Offset of the scanning light within a row/column tile. It never leaves
    /// the line and is cancelled if new ink invalidates the clue.
    pub(super) fn sweep(&self, axis: usize, index: usize, span: i32) -> Option<i32> {
        let left = self.lines[axis][index];
        (left != 0).then(|| {
            let amount = if self.reversed(axis, index) {
                left
            } else {
                SCAN - left
            };
            span * i32::from(amount) / i32::from(SCAN)
        })
    }

    pub(super) fn advance(&mut self, dt: u16) -> Option<Rect> {
        let g = self.region?;
        let mut damage = None;
        let mut mark = |rect: Rect| {
            damage = Some(damage.map_or(rect, |area: Rect| area.union(&rect)));
        };
        let mut active = false;
        for (axis, group) in self.lines.iter_mut().enumerate() {
            for (line, left) in group.iter_mut().enumerate() {
                if *left == 0 {
                    continue;
                }
                let start = line as i32 * g.cell;
                mark(if axis == 0 {
                    Rect::new(g.x, g.y + start, g.size, g.cell)
                } else {
                    Rect::new(g.x + start, g.y, g.cell, g.size)
                });
                *left = left.saturating_sub(dt);
                active |= *left != 0;
            }
        }
        for (y, row) in self.cells.iter_mut().enumerate() {
            for (x, stroke) in row.iter_mut().enumerate() {
                let left = &mut stroke.left;
                if *left == 0 {
                    continue;
                }
                mark(Rect::new(
                    g.x + x as i32 * g.cell,
                    g.y + y as i32 * g.cell,
                    g.cell,
                    g.cell,
                ));
                *left = left.saturating_sub(dt.min(255) as u8);
                active |= *left != 0;
            }
        }
        if !active {
            self.region = None;
        }
        damage
    }
}

#[system(order=PreRender)]
pub(super) fn expose(
    boards: query!(Entity, PictureSurface, ComputedRect),
    time: res!(DeltaTimeMs),
    exposure: res!(mut Exposure),
    commands: commands!(),
) {
    for (entity, surface, rect) in boards {
        let revision = surface.model.visual_revision();
        // Let older stars settle even while a finger keeps entering new cells.
        let damage = exposure.advance(time.0);
        if exposure.revision != Some(revision) {
            exposure.revision = Some(revision);
            ModelHandle::read(&surface.model, |model| exposure.sample(model));
        } else if let Some(area) = damage {
            let fit = fit_logical_canvas(
                Rect::new(0, 0, rect.0.w, rect.0.h),
                Transform::IDENTITY,
                480,
                320,
            );
            commands.invalidate_local_rect(entity, fit.apply_rect_bbox(area));
        }
    }
}
