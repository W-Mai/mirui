//! A byte per cell holds an independent 30-tick opening and one of eight
//! bearings. Changing a neighbour cannot reset an earlier leaf. After the
//! bloom, the retained surface sleeps until the next edit or generation.
use super::render::{CELL_ORIGIN, CELL_PITCH};
use super::state::MossSurface;
use crate::core::model::ModelHandle;
use crate::ecs::DeltaTimeMs;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::moss::{GRID_HEIGHT, GRID_WIDTH, MossModal, MossModel, MossTool};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

const BLOOM: u16 = 180;
const TICKS: u8 = 30;
const CLOCK_MASK: u8 = 31;
type Rows = [u32; GRID_HEIGHT as usize];

#[derive(Default)]
pub(super) struct Bloom {
    live: Rows,
    moving: Rows,
    buds: [[u8; GRID_WIDTH as usize]; GRID_HEIGHT as usize],
    revision: Option<u64>,
    generation: u32,
    tip: Option<(u8, u8)>,
    duration: u16,
    remainder: u16,
}

fn compass(dx: i32, dy: i32, fallback: u8) -> u8 {
    if dx == 0 && dy == 0 {
        return fallback;
    }
    if dx.abs() * 5 < dy.abs() * 2 {
        return if dy < 0 { 0 } else { 4 };
    }
    if dy.abs() * 5 < dx.abs() * 2 {
        return if dx > 0 { 2 } else { 6 };
    }
    match (dx > 0, dy > 0) {
        (true, false) => 1,
        (true, true) => 3,
        (false, true) => 5,
        (false, false) => 7,
    }
}

/// The new shoot travels out from the centre of its parents. The reverse
/// pose folds a falling stem towards the surviving patch. No wrapping.
fn outward(rows: &Rows, x: u8, y: u8, fallback: u8) -> u8 {
    let (mut dx, mut dy) = (0, 0);
    for j in y.saturating_sub(1)..=(y + 1).min(GRID_HEIGHT - 1) {
        for i in x.saturating_sub(1)..=(x + 1).min(GRID_WIDTH - 1) {
            if rows[usize::from(j)] & (1 << i) != 0 {
                dx += i32::from(x) - i32::from(i);
                dy += i32::from(y) - i32::from(j);
            }
        }
    }
    compass(dx, dy, fallback)
}

impl Bloom {
    fn occupancy(model: &MossModel) -> Rows {
        core::array::from_fn(|y| {
            (0..GRID_WIDTH).fold(0, |row, x| {
                row | (u32::from(model.cells().get(x, y as u8) != 0) << x)
            })
        })
    }
    pub(super) fn loaded(model: &MossModel) -> Self {
        Self {
            live: Self::occupancy(model),
            generation: model.generation(),
            duration: BLOOM,
            ..Self::default()
        }
    }

    pub(super) fn progress(&self, x: u8, y: u8) -> Option<i32> {
        let left = self.buds[y as usize][x as usize] & CLOCK_MASK;
        if left == 0 {
            return None;
        }
        let delay = (x + y) % 4;
        let passed = (TICKS - left).saturating_sub(delay);
        Some(i32::from(passed) * 100 / i32::from(TICKS - delay))
    }

    pub(super) fn facing(&self, x: u8, y: u8) -> u8 {
        self.buds[y as usize][x as usize] >> 5
    }

    pub(super) fn sample(&mut self, model: &MossModel) {
        let rows = Self::occupancy(model);
        let next_gen = model.generation() > self.generation;
        self.generation = model.generation();
        if model.modal() != MossModal::None {
            self.buds.fill([0; GRID_WIDTH as usize]);
            self.moving.fill(0);
            self.live = rows;
            self.tip = None;
            self.remainder = 0;
            return;
        }
        let tip = model.brush_tip();
        let drag = self
            .tip
            .zip(tip)
            .filter(|(a, b)| a != b)
            .map(|((a, b), (x, y))| {
                compass(i32::from(x) - i32::from(a), i32::from(y) - i32::from(b), 0)
            });
        self.tip = tip;
        if !next_gen && self.live == rows {
            return;
        }
        // Even at eight generations per second a full bloom fits one step.
        self.duration = if model.running() {
            BLOOM.min(1000 / u16::from(model.rate()))
        } else {
            BLOOM
        };
        if next_gen {
            self.remainder = 0;
        }
        for y in 0..GRID_HEIGHT {
            let r = usize::from(y);
            let diff = rows[r] ^ self.live[r];
            for x in 0..GRID_WIDTH {
                let bit = 1 << x;
                // A clover or an older flower cross-fades only on a real
                // change of age band. A stable garden has no idle clock.
                let aging = next_gen && matches!(model.cells().get(x, y), 2 | 5 | 9);
                if diff & bit == 0 && !aging {
                    continue;
                }
                let dir = if !next_gen && model.tool() == MossTool::Glider && rows[r] & bit != 0 {
                    (3 + 2 * model.rotation()) % 8
                } else if let Some(direction) = drag {
                    direction
                } else {
                    let neighbours = if rows[r] & bit != 0 {
                        &self.live
                    } else {
                        &rows
                    };
                    outward(neighbours, x, y, (3 * x + 5 * y) % 8)
                };
                self.buds[r][x as usize] = (dir << 5) | TICKS;
                self.moving[r] |= bit;
            }
        }
        self.live = rows;
    }

    pub(super) fn advance(&mut self, dt: u16) -> Option<Rect> {
        if dt == 0 || !self.moving.iter().any(|row| *row != 0) {
            return None;
        }
        let clock = dt.min(self.duration) * u16::from(TICKS) + self.remainder;
        let decrement = (clock / self.duration).min(u16::from(TICKS)) as u8;
        self.remainder = clock % self.duration;
        if decrement == 0 {
            return None;
        }
        let mut area = None;
        for (y, row) in self.moving.iter_mut().enumerate() {
            let mut bits = *row;
            if bits == 0 {
                continue;
            }
            let left = bits.trailing_zeros() as i32;
            let right = 32 - bits.leading_zeros() as i32;
            let dirty = Rect::new(
                CELL_ORIGIN.0 + left * CELL_PITCH,
                CELL_ORIGIN.1 + y as i32 * CELL_PITCH,
                (right - left) * CELL_PITCH,
                CELL_PITCH,
            )
            .inflate(Fixed::from_int(2));
            area = Some(area.map_or(dirty, |a: Rect| a.union(&dirty)));
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                let pose = &mut self.buds[y][x];
                if *pose & CLOCK_MASK <= decrement {
                    *pose = 0;
                    *row &= !(1 << x);
                } else {
                    *pose -= decrement;
                }
                bits &= bits - 1;
            }
        }
        area
    }
}

#[system(order=PreRender)]
pub(super) fn grow(
    boards: query!(Entity, MossSurface, ComputedRect),
    time: res!(DeltaTimeMs),
    bloom: res!(mut Bloom),
    commands: commands!(),
) {
    for (entity, surface, rect) in boards {
        let revision = surface.model.visual_revision();
        if bloom.revision != Some(revision) {
            bloom.revision = Some(revision);
            ModelHandle::read(&surface.model, |model| bloom.sample(model));
        }
        if let Some(area) = bloom.advance(time.0) {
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
