//! Short, bounded transitions after a stroke or a generation. An occupancy
//! mask lets a drag affect only new cells, even before the next simulation tick.
use super::render::{CELL_ORIGIN, CELL_PITCH};
use super::state::MossSurface;
use crate::core::model::ModelHandle;
use crate::ecs::DeltaTimeMs;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::moss::{GRID_HEIGHT, GRID_WIDTH, MossModal, MossModel};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

const BLOOM: u16 = 180;
type Rows = [u32; GRID_HEIGHT as usize];

#[derive(Default)]
pub(super) struct Bloom {
    live: Rows,
    changes: Rows,
    revision: Option<u64>,
    duration: u16,
    elapsed: u16,
    area: Option<Rect>,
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
            ..Self::default()
        }
    }

    pub(super) fn progress(&self, x: u8, y: u8) -> Option<i32> {
        if self.area.is_none() || self.changes[y as usize] & (1 << x) == 0 {
            return None;
        }
        // The petals along a diagonal open together. The fastest simulation
        // has a 125 ms step, so all four waves finish inside that interval.
        let delay = u16::from((x + y) % 4) * 7;
        Some(i32::from(self.elapsed.saturating_sub(delay)) * 100 / i32::from(self.duration - delay))
    }

    fn sample(&mut self, model: &MossModel) {
        let rows = Self::occupancy(model);
        if model.modal() != MossModal::None {
            self.live = rows;
            self.area = None;
            return;
        }
        if rows == self.live {
            return;
        }
        self.area = None;
        self.elapsed = 0;
        self.duration = if model.running() {
            BLOOM.min(1000 / u16::from(model.rate()))
        } else {
            BLOOM
        };
        for (y, (&old, &next)) in self.live.iter().zip(&rows).enumerate() {
            let changed = old ^ next;
            self.changes[y] = changed;
            if changed == 0 {
                continue;
            }
            let left = changed.trailing_zeros() as i32;
            let right = 32 - changed.leading_zeros() as i32;
            let row = Rect::new(
                CELL_ORIGIN.0 + left * CELL_PITCH,
                CELL_ORIGIN.1 + y as i32 * CELL_PITCH,
                (right - left) * CELL_PITCH,
                CELL_PITCH,
            )
            .inflate(Fixed::from_int(2));
            self.area = Some(self.area.map_or(row, |last| last.union(&row)));
        }
        self.live = rows;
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
        if let Some(area) = bloom.area {
            bloom.elapsed = bloom.elapsed.saturating_add(time.0);
            if bloom.elapsed >= bloom.duration {
                bloom.area = None;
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
