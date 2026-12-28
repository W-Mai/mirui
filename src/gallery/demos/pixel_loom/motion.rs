//! A stitch grows into the weave while the needle draws through it.
//! Keep one packed frame and row masks, independent of the undo history.
use super::render::{CELL, GRID_LEFT, GRID_TOP};
use super::state::PixelSurface;
use crate::ecs::DeltaTimeMs;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::pixel::{GRID_HEIGHT, GRID_WIDTH, PixelFrame, PixelModal};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

const PULL: u16 = 155;
#[derive(Default)]
pub(super) struct Stitches {
    previous: Option<(u8, PixelFrame)>,
    revision: Option<u64>,
    rows: [u16; GRID_HEIGHT as usize],
    elapsed: u16,
    area: Option<Rect>,
}

impl Stitches {
    pub(super) fn loaded(frame: u8, pixels: PixelFrame) -> Self {
        Self {
            previous: Some((frame, pixels)),
            ..Self::default()
        }
    }

    pub(super) fn phase(&self, x: u8, y: u8) -> Option<Fixed> {
        (self.area.is_some() && self.rows[y as usize] & (1 << x) != 0)
            .then(|| Fixed::from_ratio(i32::from(self.elapsed), i32::from(PULL)))
    }

    fn update(&mut self, frame: u8, next: PixelFrame) {
        self.rows.fill(0);
        self.area = None;
        self.elapsed = 0;
        let Some((index, old)) = self.previous.replace((frame, next)) else {
            return;
        };
        if index != frame {
            return;
        }
        let mut count = 0;
        for (k, (a, b)) in old.bytes().iter().zip(next.bytes()).enumerate() {
            if a == b {
                continue;
            }
            for side in 0..2 {
                let shift = side * 4;
                let color = (*b >> shift) & 15;
                if color == 0 || (*a >> shift) & 15 == color {
                    continue;
                }
                count += 1;
                // Imported frames and template changes land at once.
                if count > 2 * GRID_WIDTH {
                    self.area = None;
                    return;
                }
                let bit = k * 2 + side;
                let x = bit % GRID_WIDTH as usize;
                let y = bit / GRID_WIDTH as usize;
                self.rows[y] |= 1 << x;
                let cell = Rect::new(
                    GRID_LEFT + x as i32 * CELL,
                    GRID_TOP + y as i32 * CELL,
                    CELL,
                    CELL,
                )
                .inflate(Fixed::from_int(3));
                self.area = Some(self.area.map_or(cell, |area| area.union(&cell)));
            }
        }
    }
}

#[system(order=PreRender)]
pub(super) fn sew(
    boards: query!(Entity, PixelSurface, ComputedRect),
    time: res!(DeltaTimeMs),
    stitches: res!(mut Stitches),
    commands: commands!(),
) {
    for (entity, surface, rect) in boards {
        let model = &surface.model;
        let revision = model.visual_revision();
        if stitches.revision != Some(revision) {
            stitches.revision = Some(revision);
            if model.playing() || model.modal() != PixelModal::None {
                stitches.previous = None;
                stitches.area = None;
            } else {
                stitches.update(model.frame(), model.selected_frame());
            }
        } else if let Some(area) = stitches.area {
            stitches.elapsed = stitches.elapsed.saturating_add(time.0);
            if stitches.elapsed >= PULL {
                stitches.area = None;
            }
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
