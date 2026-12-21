use crate::prelude::*;

const WINDOW_BUDGET: usize = 8;

#[model]
pub(super) struct ListLayout {
    #[observe]
    pub rows: usize,
}

impl Default for ListLayout {
    fn default() -> Self {
        Self { rows: 4 }
    }
}

#[model]
impl ListLayout {
    pub fn resize(&mut self, height: Fixed, minimum: i32, gap: i32) {
        if height <= Fixed::ZERO {
            return;
        }
        self.rows =
            ((height.to_int() + gap) / (minimum + gap)).clamp(1, WINDOW_BUDGET as i32) as usize;
    }
}

pub(super) fn first(selected: usize, total: usize, rows: usize) -> usize {
    selected
        .saturating_sub(rows - 1)
        .min(total.saturating_sub(rows))
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/nearby/list_layout.rs"]
mod tests;
