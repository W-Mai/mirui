//! A cell stores its needle direction in three bits and the remaining
//! thread pull in five. A fast stroke never interrupts the previous stitch.
use super::render::{CELL, GRID_LEFT, GRID_TOP};
use super::state::PixelSurface;
use crate::ecs::DeltaTimeMs;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::pixel::{GRID_HEIGHT, GRID_WIDTH, PixelFrame, PixelModal, PixelModel};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

const STEPS: u8 = 31;
const STEP_MS: u16 = 5;
const DIRECTIONS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

#[derive(Default)]
pub(super) struct Stitches {
    previous: Option<(u8, PixelFrame)>,
    revision: Option<u64>,
    tip: Option<[u8; 2]>,
    needles: [[u8; GRID_WIDTH as usize]; GRID_HEIGHT as usize],
    remainder: u16,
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
        let left = self.needles[y as usize][x as usize] & STEPS;
        (left != 0).then(|| Fixed::from_ratio(i32::from(STEPS - left), i32::from(STEPS)))
    }

    pub(super) fn direction(&self, x: u8, y: u8) -> (i32, i32) {
        DIRECTIONS[(self.needles[y as usize][x as usize] >> 5) as usize]
    }

    fn clear(&mut self) {
        self.area = None;
        self.tip = None;
        self.remainder = 0;
        self.needles.fill([0; GRID_WIDTH as usize]);
    }

    pub(super) fn advance(&mut self, elapsed_ms: u16) {
        if self.area.is_none() {
            return;
        }
        let total = self.remainder.saturating_add(elapsed_ms);
        let ticks = (total / STEP_MS).min(u16::from(STEPS)) as u8;
        self.remainder = total % STEP_MS;
        if ticks == 0 {
            return;
        }
        let mut active = false;
        for needle in self.needles.iter_mut().flatten() {
            let left = *needle & STEPS;
            if left <= ticks {
                *needle = 0;
            } else {
                *needle -= ticks;
                active = true;
            }
        }
        if !active {
            self.area = None;
        }
    }

    pub(super) fn update(&mut self, model: &PixelModel) {
        if model.playing() || model.modal() != PixelModal::None {
            self.previous = None;
            self.clear();
            return;
        }
        let frame = model.frame();
        let next = model.selected_frame();
        let previous = self.previous.replace((frame, next));
        let Some((_, old)) = previous.filter(|(i, _)| *i == frame) else {
            self.clear();
            return;
        };
        let tip = model.stroke_position();
        let axis = match (self.tip, tip) {
            (Some([x, y]), Some([a, b])) if (x, y) != (a, b) => (
                (i32::from(a) - i32::from(x)).signum(),
                (i32::from(b) - i32::from(y)).signum(),
            ),
            _ => (1, -1),
        };
        self.tip = tip;
        let heading = DIRECTIONS.iter().position(|&v| v == axis).unwrap_or(7) as u8;
        let from_right = tip.is_some_and(|[x, _]| x >= GRID_WIDTH / 2);
        let mut count = 0;
        for (k, (&a, &b)) in old.bytes().iter().zip(next.bytes()).enumerate() {
            if a == b {
                continue;
            }
            for side in 0..2 {
                let shift = side * 4;
                let color = (b >> shift) & 15;
                if (a >> shift) & 15 == color {
                    continue;
                }
                count += 1;
                if count > 2 * GRID_WIDTH {
                    self.clear();
                    return;
                }
                let bit = k * 2 + side;
                let x = bit % GRID_WIDTH as usize;
                let y = bit / GRID_WIDTH as usize;
                if color == 0 {
                    self.needles[y][x] = 0;
                    continue;
                }
                let dir = if model.mirror() && (x >= usize::from(GRID_WIDTH / 2)) != from_right {
                    (12 - heading) % 8
                } else {
                    heading
                };
                self.needles[y][x] = (dir << 5) | STEPS;
                let cell = Rect::new(
                    GRID_LEFT + x as i32 * CELL,
                    GRID_TOP + y as i32 * CELL,
                    CELL,
                    CELL,
                )
                .inflate(Fixed::from_int(3));
                self.area = Some(self.area.map_or(cell, |a| a.union(&cell)));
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
        let last = stitches.area;
        stitches.advance(time.0);
        if stitches.revision.replace(revision) != Some(revision) {
            crate::core::model::ModelHandle::read(model, |m| stitches.update(m));
        } else if let Some(area) = last {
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
