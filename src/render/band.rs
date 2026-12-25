//! Pure `core` band-strip partition iterator for bounded-buffer software rendering.
//!
//! Splits any physical screen rectangle into disjoint sub-rectangles whose pixel
//! count never exceeds `cap_pixels`, preferring full-width horizontal strips and
//! falling back to single-row horizontal chunks when `area.width() > cap_pixels`.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use crate::types::PhysicalRect;
#[cfg(verus_keep_ghost)]
use crate::types::physical_rect::PhysicalRect;

#[cfg(not(verus_keep_ghost))]
pub use crate::render::backends::sw::SwBandRenderer;

/// Iterator that partitions a [`PhysicalRect`] into disjoint strips fitting
/// within a bounded pixel capacity.
///
/// - Empty areas or `cap_pixels == 0` yield zero strips.
/// - When `area.width() <= cap_pixels`, yields full-width horizontal strips of
///   up to `cap_pixels / area.width()` rows each.
/// - When `area.width() > cap_pixels`, falls back to 1-pixel-tall horizontal
///   chunks of up to `cap_pixels` pixels each so arbitrarily narrow buffers
///   still partition the full area without error or overflow.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BandStripIter {
    start_x: u16,
    end_x: u16,
    end_y: u16,
    cur_x: u16,
    cur_y: u16,
    strip_w: u16,
    strip_h: u16,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl BandStripIter {
    /// Construct a strip partitioner over `area` bounded by `cap_pixels` pixels per strip.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                crate::types::physical_rect::verus_proofs::spec_valid(area),
            ensures
                verus_proofs::spec_wf(ret),
                verus_proofs::spec_inv(ret, area, cap_pixels),
                crate::types::physical_rect::verus_proofs::spec_empty(area) || cap_pixels == 0
                    ==> verus_proofs::spec_exhausted(ret),
                forall|px: int, py: int| !verus_proofs::spec_visited(ret, area, px, py),
    ))]
    pub const fn new(area: PhysicalRect, cap_pixels: usize) -> Self {
        if area.is_empty() || cap_pixels == 0 {
            return Self {
                start_x: 0,
                end_x: 0,
                end_y: 0,
                cur_x: 0,
                cur_y: 0,
                strip_w: 1,
                strip_h: 1,
            };
        }
        let w = area.width() as usize;
        let h = area.height() as usize;
        let (strip_w, strip_h) = if w <= cap_pixels {
            let max_rows = cap_pixels / w;
            let sh = if max_rows >= h {
                area.height()
            } else {
                max_rows as u16
            };
            #[cfg(verus_keep_ghost)]
            proof! {
                verus_proofs::lemma_strip_dims_within_cap(w, h, cap_pixels, sh as usize);
            }
            (area.width(), sh)
        } else {
            (cap_pixels as u16, 1)
        };
        Self {
            start_x: area.x(),
            end_x: area.right(),
            end_y: area.bottom(),
            cur_x: area.x(),
            cur_y: area.y(),
            strip_w,
            strip_h,
        }
    }

    /// Yield the next disjoint strip in scanline order, or `None` once exhausted.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                verus_proofs::spec_wf(*old(self)),
            ensures
                verus_proofs::spec_wf(*final(self)),
                verus_proofs::spec_step_post(*old(self), *final(self), ret),
    ))]
    pub fn next_strip(&mut self) -> Option<PhysicalRect> {
        if self.cur_y >= self.end_y || self.cur_x >= self.end_x {
            return None;
        }
        let rem_x = self.end_x - self.cur_x;
        let rem_y = self.end_y - self.cur_y;
        let w = if rem_x < self.strip_w {
            rem_x
        } else {
            self.strip_w
        };
        let h = if rem_y < self.strip_h {
            rem_y
        } else {
            self.strip_h
        };
        let rect = PhysicalRect::new(self.cur_x, self.cur_y, w, h)?;
        let next_x = self.cur_x + w;
        if next_x < self.end_x {
            self.cur_x = next_x;
        } else {
            self.cur_x = self.start_x;
            self.cur_y += h;
        }
        Some(rect)
    }
}

impl Iterator for BandStripIter {
    type Item = PhysicalRect;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.next_strip()
    }
}

impl core::iter::FusedIterator for BandStripIter {}

#[cfg(test)]
#[path = "../../tests/unit/render/band.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/render/band.rs"]
mod kani_proofs;

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/render/band.rs"]
mod verus_proofs;
