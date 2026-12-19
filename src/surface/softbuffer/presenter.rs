//! Platform-agnostic presentation contract, multi-buffer damage trackers, and
//! strided RGBA-to-BGRA/XRGB pixel packing shared across desktop presenters.

use alloc::sync::Arc;

use winit::window::Window;

use super::SoftbufferError;
use crate::render::RenderError;
use crate::types::PhysicalRect;

/// Maximum disjoint damage rectangles tracked per frame / swapchain slot on
/// the stack (zero heap allocations). Exceeding this merges the minimum-waste
/// pair so two distant small regions (e.g. top-left toast + bottom dock) never
/// collapse into a full-window bounding box.
pub(super) const DAMAGE_RECT_CAPACITY: usize = 8;

/// Stack-resident bounded set of physical damage rectangles (`O(1)` storage,
/// zero heap allocations).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DamageRects<const CAP: usize> {
    rects: [PhysicalRect; CAP],
    len: usize,
}

impl<const CAP: usize> DamageRects<CAP> {
    pub(super) const fn new() -> Self {
        Self {
            rects: [PhysicalRect::EMPTY; CAP],
            len: 0,
        }
    }

    pub(super) const fn from_rect(rect: PhysicalRect) -> Self {
        let mut set = Self::new();
        if !rect.is_empty() && CAP > 0 {
            set.rects[0] = rect;
            set.len = 1;
        }
        set
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub(super) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[PhysicalRect] {
        &self.rects[..self.len]
    }

    #[inline]
    fn rect_area(r: PhysicalRect) -> u64 {
        u64::from(r.width()) * u64::from(r.height())
    }

    #[inline]
    fn contains(outer: PhysicalRect, inner: PhysicalRect) -> bool {
        outer.x() <= inner.x()
            && outer.y() <= inner.y()
            && outer.right() >= inner.right()
            && outer.bottom() >= inner.bottom()
    }

    #[inline]
    fn overlaps_or_touches(a: PhysicalRect, b: PhysicalRect) -> bool {
        a.x() <= b.right() && a.right() >= b.x() && a.y() <= b.bottom() && a.bottom() >= b.y()
    }

    pub(super) fn push(&mut self, mut rect: PhysicalRect) {
        if rect.is_empty() || CAP == 0 {
            return;
        }
        // Absorb contained or overlapping rectangles in place.
        loop {
            let mut merged_any = false;
            let mut i = 0;
            while i < self.len {
                let existing = self.rects[i];
                if Self::contains(existing, rect) {
                    return;
                }
                if Self::contains(rect, existing) || Self::overlaps_or_touches(existing, rect) {
                    rect = existing.union(rect);
                    self.len -= 1;
                    self.rects[i] = self.rects[self.len];
                    merged_any = true;
                    continue;
                }
                i += 1;
            }
            if !merged_any {
                break;
            }
        }

        if self.len < CAP {
            self.rects[self.len] = rect;
            self.len += 1;
            return;
        }

        // Capacity full: find the pair (either two existing rects or an existing
        // rect with `rect`) whose union adds the least wasted pixels.
        let mut best_waste = u64::MAX;
        let mut best_pair: (usize, usize) = (0, CAP);
        for i in 0..self.len {
            let a = self.rects[i];
            let a_area = Self::rect_area(a);
            for j in (i + 1)..self.len {
                let b = self.rects[j];
                let u = a.union(b);
                let waste = Self::rect_area(u).saturating_sub(a_area + Self::rect_area(b));
                if waste < best_waste {
                    best_waste = waste;
                    best_pair = (i, j);
                }
            }
            let u = a.union(rect);
            let waste = Self::rect_area(u).saturating_sub(a_area + Self::rect_area(rect));
            if waste < best_waste {
                best_waste = waste;
                best_pair = (i, CAP);
            }
        }

        let (i, j) = best_pair;
        if j == CAP {
            self.rects[i] = self.rects[i].union(rect);
        } else {
            self.rects[i] = self.rects[i].union(self.rects[j]);
            self.rects[j] = rect;
        }
    }

    pub(super) fn extend(&mut self, other: &Self) {
        for &rect in other.as_slice() {
            self.push(rect);
        }
    }

    pub(super) fn intersected(&self, bounds: PhysicalRect) -> Self {
        let mut out = Self::new();
        for &rect in self.as_slice() {
            if let Some(clipped) = rect.intersection(bounds) {
                out.push(clipped);
            }
        }
        out
    }

    #[cfg(test)]
    pub(super) fn total_pixels(&self) -> u64 {
        self.as_slice().iter().copied().map(Self::rect_area).sum()
    }
}

/// Platform presentation backend behind [`super::SoftbufferSurface`].
///
/// Implementations own any OS swapchain/surface handles and must reconcile
/// dimension changes lazily inside [`DesktopPresenter::present`] without
/// per-frame heap allocations on the steady-state path.
pub(super) trait DesktopPresenter: Sized {
    /// Attach a presenter to the given desktop `window`.
    fn new(window: &Arc<Window>) -> Result<Self, SoftbufferError>;

    /// Present the damaged regions `cur_damage` from the `phys_w × phys_h`
    /// `RGBA8888` shadow framebuffer (`src_rgba`).
    fn present(
        &mut self,
        src_rgba: &[u8],
        phys_w: u16,
        phys_h: u16,
        cur_damage: &DamageRects<DAMAGE_RECT_CAPACITY>,
    ) -> Result<(), RenderError>;
}

/// Fixed-capacity explicit-slot damage ring for multi-buffered presenters
/// (such as macOS `IOSurface` rings or N-slot Wayland `wl_shm` pools).
///
/// Uses stack-resident fixed storage (zero heap allocations) and tracks each
/// slot's accumulated missed-frame dirty rectangles so every steady-state
/// present packs strictly `O(damage)` pixels without bridging distant regions.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct DamageRing<const MAX_SLOTS: usize> {
    pending: [DamageRects<DAMAGE_RECT_CAPACITY>; MAX_SLOTS],
    len: usize,
    last_presented: Option<usize>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<const MAX_SLOTS: usize> DamageRing<MAX_SLOTS> {
    pub(super) const fn new() -> Self {
        Self {
            pending: [DamageRects::new(); MAX_SLOTS],
            len: 0,
            last_presented: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.pending = [DamageRects::new(); MAX_SLOTS];
        self.len = 0;
        self.last_presented = None;
    }

    pub(super) fn record_damage(&mut self, damage: &DamageRects<DAMAGE_RECT_CAPACITY>) {
        for slot in &mut self.pending[..self.len] {
            slot.extend(damage);
        }
    }

    /// Select an idle slot index or return `None` when a fresh slot should be
    /// allocated (up to `MAX_SLOTS`). Never picks `last_presented` once at
    /// least two slots exist, preventing compositor no-op updates and tearing.
    pub(super) fn choose_slot(&self, mut is_in_use: impl FnMut(usize) -> bool) -> Option<usize> {
        for idx in 0..self.len {
            if Some(idx) != self.last_presented && !is_in_use(idx) {
                return Some(idx);
            }
        }
        if self.len < MAX_SLOTS {
            return None;
        }
        let fallback = self.last_presented.map_or(0, |prev| (prev + 1) % self.len);
        Some(fallback)
    }

    pub(super) fn push_slot(&mut self, full: PhysicalRect) -> usize {
        debug_assert!(self.len < MAX_SLOTS, "DamageRing exceeded MAX_SLOTS");
        let idx = self.len;
        self.pending[idx] = DamageRects::from_rect(full);
        self.len += 1;
        idx
    }

    pub(super) fn take_slot_damage(
        &mut self,
        idx: usize,
        full: PhysicalRect,
    ) -> DamageRects<DAMAGE_RECT_CAPACITY> {
        let copy = self.pending[idx].intersected(full);
        self.pending[idx].clear();
        self.last_presented = Some(idx);
        copy
    }
}

/// Rolling buffer-age damage history for swapchains that report `age()`
/// (such as `softbuffer`'s Win32 / X11 / Wayland / KMS backends or EGL
/// `EXT_buffer_age`).
///
/// Tracks the last `DEPTH` presented damage sets in stack storage (zero heap
/// allocations) and supports buffer ages `1..=(DEPTH + 1)`, falling back to
/// `full` whenever a slot is brand new (`age == 0`) or older than tracked
/// history.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) struct DamageHistory<const DEPTH: usize> {
    recent: [DamageRects<DAMAGE_RECT_CAPACITY>; DEPTH],
    next_write: usize,
    len: usize,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl<const DEPTH: usize> DamageHistory<DEPTH> {
    pub(super) const fn new() -> Self {
        Self {
            recent: [DamageRects::new(); DEPTH],
            next_write: 0,
            len: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.recent = [DamageRects::new(); DEPTH];
        self.next_write = 0;
        self.len = 0;
    }

    /// Compute the damaged regions that must be repacked into a buffer whose
    /// swapchain reports `age`.
    pub(super) fn pack_rects(
        &self,
        age: u8,
        cur_damage: &DamageRects<DAMAGE_RECT_CAPACITY>,
        full: PhysicalRect,
    ) -> DamageRects<DAMAGE_RECT_CAPACITY> {
        if age == 0 {
            return DamageRects::from_rect(full);
        }
        let missed_frames = usize::from(age - 1);
        if missed_frames == 0 {
            return cur_damage.intersected(full);
        }
        if missed_frames > DEPTH || missed_frames > self.len {
            return DamageRects::from_rect(full);
        }
        let mut combined = *cur_damage;
        for step in 1..=missed_frames {
            let idx = (self.next_write + DEPTH - step) % DEPTH;
            combined.extend(&self.recent[idx]);
        }
        let clipped = combined.intersected(full);
        if clipped.is_empty() {
            DamageRects::from_rect(full)
        } else {
            clipped
        }
    }

    /// Record the damage regions that were just presented on the current frame.
    pub(super) fn record_presented(&mut self, cur_damage: &DamageRects<DAMAGE_RECT_CAPACITY>) {
        if DEPTH == 0 {
            return;
        }
        self.recent[self.next_write] = *cur_damage;
        self.next_write = (self.next_write + 1) % DEPTH;
        if self.len < DEPTH {
            self.len += 1;
        }
    }
}

/// Pack `RGBA8888` byte pixels (`[R, G, B, A]`) inside `rect` into a strided
/// little-endian `BGRA` / `XRGB` `u32` buffer without allocating.
///
/// When `OPAQUE_ALPHA` is `true`, each output word is `0xFFRRGGBB` (`[B, G, R, 0xFF]`,
/// matching macOS `'BGRA'`). When `false`, each output word is `0x00RRGGBB`
/// (matching `softbuffer`'s `XRGB` buffer contract).
///
/// Returns `false` without mutating `dst` if `rect` falls outside either slice.
#[inline]
pub(crate) fn pack_rgba8888_rect_to_bgra_strided<const OPAQUE_ALPHA: bool>(
    src: &[u8],
    src_stride_px: usize,
    dst: &mut [u32],
    dst_stride_px: usize,
    rect: PhysicalRect,
) -> bool {
    if rect.is_empty() {
        return true;
    }
    if src_stride_px == 0 || dst_stride_px == 0 {
        return false;
    }
    let x0 = usize::from(rect.x());
    let y0 = usize::from(rect.y());
    let x1 = usize::from(rect.right());
    let y1 = usize::from(rect.bottom());
    if x1 > src_stride_px || x1 > dst_stride_px {
        return false;
    }
    let Some(needed_src) = y1
        .checked_mul(src_stride_px)
        .and_then(|px| px.checked_mul(4))
    else {
        return false;
    };
    let Some(needed_dst) = y1.checked_mul(dst_stride_px) else {
        return false;
    };
    if src.len() < needed_src || dst.len() < needed_dst {
        return false;
    }

    if x0 == 0 && x1 == src_stride_px && src_stride_px == dst_stride_px {
        let px_start = y0 * src_stride_px;
        let px_end = y1 * src_stride_px;
        pack_rgba8888_slice_to_bgra::<OPAQUE_ALPHA>(
            &src[px_start * 4..px_end * 4],
            &mut dst[px_start..px_end],
        );
        return true;
    }
    for row in y0..y1 {
        let src_start = (row * src_stride_px + x0) * 4;
        let src_end = (row * src_stride_px + x1) * 4;
        let dst_start = row * dst_stride_px + x0;
        let dst_end = row * dst_stride_px + x1;
        pack_rgba8888_slice_to_bgra::<OPAQUE_ALPHA>(
            &src[src_start..src_end],
            &mut dst[dst_start..dst_end],
        );
    }
    true
}

#[inline]
pub(crate) fn pack_rgba8888_slice_to_bgra<const OPAQUE_ALPHA: bool>(src: &[u8], dst: &mut [u32]) {
    let alpha_mask: u32 = if OPAQUE_ALPHA { 0xFF00_0000 } else { 0 };
    let mut src_chunks = src.chunks_exact(16);
    let mut dst_chunks = dst.chunks_exact_mut(4);
    for (s, d) in (&mut src_chunks).zip(&mut dst_chunks) {
        d[0] = (u32::from_be_bytes([s[0], s[1], s[2], s[3]]) >> 8) | alpha_mask;
        d[1] = (u32::from_be_bytes([s[4], s[5], s[6], s[7]]) >> 8) | alpha_mask;
        d[2] = (u32::from_be_bytes([s[8], s[9], s[10], s[11]]) >> 8) | alpha_mask;
        d[3] = (u32::from_be_bytes([s[12], s[13], s[14], s[15]]) >> 8) | alpha_mask;
    }
    for (s, d) in src_chunks
        .remainder()
        .chunks_exact(4)
        .zip(dst_chunks.into_remainder().iter_mut())
    {
        *d = (u32::from_be_bytes([s[0], s[1], s[2], s[3]]) >> 8) | alpha_mask;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_ring_accumulates_missed_frames_without_full_repack() {
        let full = PhysicalRect::from_size(3840, 2160);
        let d_a = DamageRects::from_rect(PhysicalRect::new(100, 100, 640, 480).unwrap());
        let d_b = DamageRects::from_rect(PhysicalRect::new(200, 200, 640, 480).unwrap());
        let mut ring = DamageRing::<3>::new();

        // Frame 0: allocates slot 0, packs full.
        ring.record_damage(&d_a);
        assert_eq!(ring.choose_slot(|_| false), None);
        let s0 = ring.push_slot(full);
        assert_eq!(ring.take_slot_damage(s0, full).as_slice(), &[full]);

        // Frame 1: slot 0 was just presented -> allocates slot 1, packs full; slot 0 records d_b.
        ring.record_damage(&d_b);
        assert_eq!(ring.choose_slot(|_| false), None);
        let s1 = ring.push_slot(full);
        assert_eq!(ring.take_slot_damage(s1, full).as_slice(), &[full]);

        // Frame 2: slot 0 is idle -> reuses slot 0, packs ONLY d_b U d_a (never full 4K).
        ring.record_damage(&d_a);
        assert_eq!(ring.choose_slot(|_| false), Some(0));
        assert_eq!(
            ring.take_slot_damage(0, full).as_slice(),
            &[d_b.as_slice()[0].union(d_a.as_slice()[0])]
        );

        // Frame 3: slot 1 is idle -> reuses slot 1, packs ONLY d_a.
        ring.record_damage(&d_a);
        assert_eq!(ring.choose_slot(|_| false), Some(1));
        assert_eq!(ring.take_slot_damage(1, full), d_a);
    }

    #[test]
    fn damage_ring_preserves_disjoint_opposite_corner_regions() {
        let full = PhysicalRect::from_size(2880, 1800);
        let top_toast = PhysicalRect::new(10, 72, 240, 58).unwrap();
        let bottom_dock = PhysicalRect::new(1026, 1690, 828, 104).unwrap();
        let mut frame = DamageRects::new();
        frame.push(top_toast);
        frame.push(bottom_dock);
        assert_eq!(frame.as_slice().len(), 2);
        assert_eq!(
            frame.total_pixels(),
            240 * 58 + 828 * 104,
            "opposite-corner regions must stay disjoint instead of uniting into 61% of the screen"
        );

        let mut ring = DamageRing::<3>::new();
        let s0 = ring.push_slot(full);
        ring.take_slot_damage(s0, full);
        let s1 = ring.push_slot(full);
        ring.take_slot_damage(s1, full);

        ring.record_damage(&frame);
        let taken = ring.take_slot_damage(0, full);
        assert_eq!(taken.as_slice().len(), 2);
        assert_eq!(taken.total_pixels(), 240 * 58 + 828 * 104);
    }

    #[test]
    fn damage_ring_allocates_third_slot_when_earlier_slots_busy_and_falls_back_round_robin() {
        let full = PhysicalRect::from_size(1920, 1080);
        let d0 = DamageRects::from_rect(PhysicalRect::new(10, 10, 100, 100).unwrap());
        let mut ring = DamageRing::<3>::new();

        let s0 = ring.push_slot(full);
        ring.take_slot_damage(s0, full);
        let s1 = ring.push_slot(full);
        ring.take_slot_damage(s1, full);

        // Slot 0 still busy on GPU -> asks for slot 2.
        assert_eq!(ring.choose_slot(|idx| idx == 0), None);
        let s2 = ring.push_slot(full);
        ring.take_slot_damage(s2, full);
        assert_eq!(s2, 2);

        // All 3 slots busy -> round-robin fallback picks (last_presented + 1) % 3 = 0 != 2.
        ring.record_damage(&d0);
        assert_eq!(ring.choose_slot(|_| true), Some(0));
    }

    #[test]
    fn damage_history_covers_single_double_triple_and_quad_buffer_ages() {
        let full = PhysicalRect::from_size(3840, 2160);
        let r0 = PhysicalRect::new(10, 10, 100, 100).unwrap();
        let r1 = PhysicalRect::new(200, 10, 100, 100).unwrap();
        let r2 = PhysicalRect::new(400, 10, 100, 100).unwrap();
        let r3 = PhysicalRect::new(600, 10, 100, 100).unwrap();
        let r4 = PhysicalRect::new(800, 10, 100, 100).unwrap();
        let d0 = DamageRects::from_rect(r0);
        let d1 = DamageRects::from_rect(r1);
        let d2 = DamageRects::from_rect(r2);
        let d3 = DamageRects::from_rect(r3);
        let d4 = DamageRects::from_rect(r4);

        let mut history = DamageHistory::<4>::new();
        // Brand-new buffer (age 0) always repacks full.
        assert_eq!(history.pack_rects(0, &d0, full).as_slice(), &[full]);
        // Insufficient history for age 2 falls back safely to full.
        assert_eq!(history.pack_rects(2, &d0, full).as_slice(), &[full]);
        history.record_presented(&d0);

        // Single-buffered (age 1): packs only current damage.
        assert_eq!(history.pack_rects(1, &d1, full).as_slice(), &[r1]);
        // Double-buffered (age 2): keeps disjoint r1 and r0 separate (no wasted gap!).
        assert_eq!(history.pack_rects(2, &d1, full).as_slice(), &[r1, r0]);
        // Triple-buffered (age 3) with only 1 prior frame -> falls back to full.
        assert_eq!(history.pack_rects(3, &d1, full).as_slice(), &[full]);
        history.record_presented(&d1);

        // Triple-buffered (age 3) now has 2 prior frames (d1, d0).
        assert_eq!(history.pack_rects(3, &d2, full).as_slice(), &[r2, r1, r0]);
        history.record_presented(&d2);

        // Quad-buffered (age 4) covers r3 + r2 + r1 + r0 disjointly.
        assert_eq!(
            history.pack_rects(4, &d3, full).as_slice(),
            &[r3, r2, r1, r0]
        );
        history.record_presented(&d3);

        // Age 5 uses all 4 tracked frames; age 6 exceeds DEPTH + 1 -> full.
        assert_eq!(
            history.pack_rects(5, &d4, full).as_slice(),
            &[r4, r3, r2, r1, r0]
        );
        assert_eq!(history.pack_rects(6, &d4, full).as_slice(), &[full]);

        // Reset clears history after resize.
        history.reset();
        assert_eq!(history.pack_rects(2, &d4, full).as_slice(), &[full]);
    }

    #[test]
    fn pack_strided_supports_both_xrgb_and_opaque_bgra_and_rejects_oob() {
        let mut src = [0u8; 4 * 2 * 4];
        // Pixel (1, 1) = RGBA(0x12, 0x34, 0x56, 0x80)
        src[5 * 4..5 * 4 + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0x80]);
        // Pixel (2, 1) = RGBA(0xAB, 0xCD, 0xEF, 0x40)
        src[6 * 4..6 * 4 + 4].copy_from_slice(&[0xAB, 0xCD, 0xEF, 0x40]);

        let rect = PhysicalRect::new(1, 1, 2, 1).unwrap();

        // XRGB (OPAQUE_ALPHA = false), packed stride = 4.
        let mut xrgb = [0xDEAD_BEEFu32; 8];
        assert!(pack_rgba8888_rect_to_bgra_strided::<false>(
            &src, 4, &mut xrgb, 4, rect
        ));
        assert_eq!(xrgb[4], 0xDEAD_BEEF);
        assert_eq!(xrgb[5], 0x0012_3456);
        assert_eq!(xrgb[6], 0x00AB_CDEF);
        assert_eq!(xrgb[7], 0xDEAD_BEEF);

        // Opaque BGRA (OPAQUE_ALPHA = true), padded dst stride = 6 (row 1 starts at 6).
        let mut bgra = [0xDEAD_BEEFu32; 12];
        assert!(pack_rgba8888_rect_to_bgra_strided::<true>(
            &src, 4, &mut bgra, 6, rect
        ));
        assert_eq!(bgra[6], 0xDEAD_BEEF);
        assert_eq!(bgra[7], 0xFF12_3456);
        assert_eq!(bgra[8], 0xFFAB_CDEF);
        assert_eq!(bgra[9], 0xDEAD_BEEF);

        // Out-of-bounds rect rejected without panicking or mutating dst.
        let mut tiny = [0x1122_3344u32; 2];
        assert!(!pack_rgba8888_rect_to_bgra_strided::<true>(
            &src, 4, &mut tiny, 4, rect
        ));
        assert_eq!(tiny, [0x1122_3344; 2]);
    }
}
