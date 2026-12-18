//! Platform-agnostic presentation contract, multi-buffer damage trackers, and
//! strided RGBA-to-BGRA/XRGB pixel packing shared across desktop presenters.

use alloc::sync::Arc;

use winit::window::Window;

use super::SoftbufferError;
use crate::render::RenderError;
use crate::types::PhysicalRect;

/// Platform presentation backend behind [`super::SoftbufferSurface`].
///
/// Implementations own any OS swapchain/surface handles and must reconcile
/// dimension changes lazily inside [`DesktopPresenter::present`] without
/// per-frame heap allocations on the steady-state path.
pub(super) trait DesktopPresenter: Sized {
    /// Attach a presenter to the given desktop `window`.
    fn new(window: &Arc<Window>) -> Result<Self, SoftbufferError>;

    /// Present the damaged region `cur_damage` from the `phys_w × phys_h`
    /// `RGBA8888` shadow framebuffer (`src_rgba`).
    fn present(
        &mut self,
        src_rgba: &[u8],
        phys_w: u16,
        phys_h: u16,
        cur_damage: PhysicalRect,
    ) -> Result<(), RenderError>;
}

/// Fixed-capacity explicit-slot damage ring for multi-buffered presenters
/// (such as macOS `IOSurface` rings or N-slot Wayland `wl_shm` pools).
///
/// Uses stack-resident fixed storage (zero heap allocations) and tracks each
/// slot's accumulated missed-frame dirty rectangle so every steady-state
/// present packs strictly `O(damage)` pixels.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct DamageRing<const MAX_SLOTS: usize> {
    pending: [PhysicalRect; MAX_SLOTS],
    len: usize,
    last_presented: Option<usize>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<const MAX_SLOTS: usize> DamageRing<MAX_SLOTS> {
    pub(super) const fn new() -> Self {
        Self {
            pending: [PhysicalRect::EMPTY; MAX_SLOTS],
            len: 0,
            last_presented: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.pending = [PhysicalRect::EMPTY; MAX_SLOTS];
        self.len = 0;
        self.last_presented = None;
    }

    pub(super) fn record_damage(&mut self, damage: PhysicalRect) {
        for rect in &mut self.pending[..self.len] {
            *rect = rect.union(damage);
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
        self.pending[idx] = full;
        self.len += 1;
        idx
    }

    pub(super) fn take_slot_damage(&mut self, idx: usize, full: PhysicalRect) -> PhysicalRect {
        let copy = self.pending[idx]
            .intersection(full)
            .unwrap_or(PhysicalRect::EMPTY);
        self.pending[idx] = PhysicalRect::EMPTY;
        self.last_presented = Some(idx);
        copy
    }
}

/// Rolling buffer-age damage history for swapchains that report `age()`
/// (such as `softbuffer`'s Win32 / X11 / Wayland / KMS backends or EGL
/// `EXT_buffer_age`).
///
/// Tracks the last `DEPTH` presented damage rectangles in stack storage (zero
/// heap allocations) and supports buffer ages `1..=(DEPTH + 1)`, falling back
/// to `full` whenever a slot is brand new (`age == 0`) or older than tracked
/// history.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) struct DamageHistory<const DEPTH: usize> {
    recent: [PhysicalRect; DEPTH],
    next_write: usize,
    len: usize,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl<const DEPTH: usize> DamageHistory<DEPTH> {
    pub(super) const fn new() -> Self {
        Self {
            recent: [PhysicalRect::EMPTY; DEPTH],
            next_write: 0,
            len: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.recent = [PhysicalRect::EMPTY; DEPTH];
        self.next_write = 0;
        self.len = 0;
    }

    /// Compute the bounding region that must be repacked into a buffer whose
    /// swapchain reports `age`.
    pub(super) fn pack_rect(
        &self,
        age: u8,
        cur_damage: PhysicalRect,
        full: PhysicalRect,
    ) -> PhysicalRect {
        if age == 0 {
            return full;
        }
        let missed_frames = usize::from(age - 1);
        if missed_frames == 0 {
            return cur_damage.intersection(full).unwrap_or(PhysicalRect::EMPTY);
        }
        if missed_frames > DEPTH || missed_frames > self.len {
            return full;
        }
        let mut combined = cur_damage;
        for step in 1..=missed_frames {
            let idx = (self.next_write + DEPTH - step) % DEPTH;
            combined = combined.union(self.recent[idx]);
        }
        combined.intersection(full).unwrap_or(full)
    }

    /// Record the damage rectangle that was just presented on the current frame.
    pub(super) fn record_presented(&mut self, cur_damage: PhysicalRect) {
        if DEPTH == 0 {
            return;
        }
        self.recent[self.next_write] = cur_damage;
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
        let d_a = PhysicalRect::new(100, 100, 640, 480).unwrap();
        let d_b = PhysicalRect::new(200, 200, 640, 480).unwrap();
        let mut ring = DamageRing::<3>::new();

        // Frame 0: allocates slot 0, packs full.
        ring.record_damage(d_a);
        assert_eq!(ring.choose_slot(|_| false), None);
        let s0 = ring.push_slot(full);
        assert_eq!(ring.take_slot_damage(s0, full), full);

        // Frame 1: slot 0 was just presented -> allocates slot 1, packs full; slot 0 records d_b.
        ring.record_damage(d_b);
        assert_eq!(ring.choose_slot(|_| false), None);
        let s1 = ring.push_slot(full);
        assert_eq!(ring.take_slot_damage(s1, full), full);

        // Frame 2: slot 0 is idle -> reuses slot 0, packs ONLY d_b U d_a (never full 4K).
        ring.record_damage(d_a);
        assert_eq!(ring.choose_slot(|_| false), Some(0));
        assert_eq!(ring.take_slot_damage(0, full), d_b.union(d_a));

        // Frame 3: slot 1 is idle -> reuses slot 1, packs ONLY d_a.
        ring.record_damage(d_a);
        assert_eq!(ring.choose_slot(|_| false), Some(1));
        assert_eq!(ring.take_slot_damage(1, full), d_a);
    }

    #[test]
    fn damage_ring_allocates_third_slot_when_earlier_slots_busy_and_falls_back_round_robin() {
        let full = PhysicalRect::from_size(1920, 1080);
        let d0 = PhysicalRect::new(10, 10, 100, 100).unwrap();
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
        ring.record_damage(d0);
        assert_eq!(ring.choose_slot(|_| true), Some(0));
    }

    #[test]
    fn damage_history_covers_single_double_triple_and_quad_buffer_ages() {
        let full = PhysicalRect::from_size(3840, 2160);
        let d0 = PhysicalRect::new(10, 10, 100, 100).unwrap();
        let d1 = PhysicalRect::new(200, 10, 100, 100).unwrap();
        let d2 = PhysicalRect::new(400, 10, 100, 100).unwrap();
        let d3 = PhysicalRect::new(600, 10, 100, 100).unwrap();
        let d4 = PhysicalRect::new(800, 10, 100, 100).unwrap();

        let mut history = DamageHistory::<4>::new();
        // Brand-new buffer (age 0) always repacks full.
        assert_eq!(history.pack_rect(0, d0, full), full);
        // Insufficient history for age 2 falls back safely to full.
        assert_eq!(history.pack_rect(2, d0, full), full);
        history.record_presented(d0);

        // Single-buffered (age 1): packs only current damage.
        assert_eq!(history.pack_rect(1, d1, full), d1);
        // Double-buffered (age 2): unions d1 + d0.
        assert_eq!(history.pack_rect(2, d1, full), d1.union(d0));
        // Triple-buffered (age 3) with only 1 prior frame -> falls back to full.
        assert_eq!(history.pack_rect(3, d1, full), full);
        history.record_presented(d1);

        // Triple-buffered (age 3) now has 2 prior frames (d1, d0) -> unions d2 + d1 + d0.
        assert_eq!(history.pack_rect(3, d2, full), d2.union(d1).union(d0));
        history.record_presented(d2);

        // Quad-buffered (age 4) unions d3 + d2 + d1 + d0.
        assert_eq!(
            history.pack_rect(4, d3, full),
            d3.union(d2).union(d1).union(d0)
        );
        history.record_presented(d3);

        // Age 5 uses all 4 tracked frames; age 6 exceeds DEPTH + 1 -> full.
        assert_eq!(
            history.pack_rect(5, d4, full),
            d4.union(d3).union(d2).union(d1).union(d0)
        );
        assert_eq!(history.pack_rect(6, d4, full), full);

        // Reset clears history after resize.
        history.reset();
        assert_eq!(history.pack_rect(2, d4, full), full);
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
