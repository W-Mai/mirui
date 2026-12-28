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

#[derive(Default)]
pub(super) struct Exposure {
    level: Option<u8>,
    picture: PackedPicture,
    matches: u32,
    revision: Option<u64>,
    cells: [[u8; 10]; 10],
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
            self.cells.fill([0; 10]);
            self.lines.fill([0; 10]);
            self.region = None;
        }
        let mut changed = false;
        for id in 0..size * size {
            let mark = model.cell(id);
            if mark == self.picture.get(id) {
                continue;
            }
            self.picture.set(id, mark);
            if !reset {
                self.cells[usize::from(id / size)][usize::from(id % size)] =
                    if mark == PictureCell::Unknown { 0 } else { INK };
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
                    }
                }
            }
            self.region = Some(board_geometry(model));
        }
        self.matches = matched;
    }

    /// Clock is in milliseconds, independent of the panel refresh rate.
    pub(super) fn ink(&self, x: usize, y: usize) -> i32 {
        i32::from(self.cells[y][x]) * 100 / i32::from(INK)
    }

    /// Offset of the scanning light within a row/column tile. It never leaves
    /// the line and is cancelled if new ink invalidates the clue.
    pub(super) fn sweep(&self, axis: usize, index: usize, span: i32) -> Option<i32> {
        let left = self.lines[axis][index];
        (left != 0).then(|| span * i32::from(SCAN - left) / i32::from(SCAN))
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
            for (x, left) in row.iter_mut().enumerate() {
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
