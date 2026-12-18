//! Zero-copy macOS `IOSurface` + `CALayer` presenter for [`super::SoftbufferSurface`].
//!
//! `softbuffer`'s CoreGraphics backend allocates a fresh `width * height * 4`
//! byte buffer on every frame (`age() == 0`), faults every page on write, and
//! hands a full-window `CGImage` to CoreAnimation even when only a small region
//! changed. At 2× Retina fullscreen (30+ MB per frame) that dominates frame time.
//!
//! Presenting through a small ring of reusable `BGRA` `IOSurface`s bound directly
//! to a dedicated `CALayer` eliminates per-frame allocations and kernel page
//! faults, packs only each slot's accumulated dirty rectangle (`O(damage)`), and
//! lets WindowServer composite straight out of unified memory without copying.

use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityTopLeft};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use super::SoftbufferError;
use crate::render::RenderError;
use crate::types::PhysicalRect;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type IOSurfaceRef = *mut c_void;

/// `kCFNumberSInt32Type` from `<CoreFoundation/CFNumber.h>`.
const K_CF_NUMBER_SINT32_TYPE: isize = 3;

/// `kCVPixelFormatType_32BGRA` (`'BGRA'`) — native macOS CoreAnimation pixel format.
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// Maximum pooled `IOSurface` slots (triple-buffered for tear-free 120 Hz ProMotion).
const MAX_RING_SLOTS: usize = 3;

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    static kIOSurfaceWidth: CFStringRef;
    static kIOSurfaceHeight: CFStringRef;
    static kIOSurfaceBytesPerElement: CFStringRef;
    static kIOSurfaceBytesPerRow: CFStringRef;
    static kIOSurfaceAllocSize: CFStringRef;
    static kIOSurfacePixelFormat: CFStringRef;

    fn IOSurfaceCreate(properties: CFDictionaryRef) -> IOSurfaceRef;
    fn IOSurfaceLock(buffer: IOSurfaceRef, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(buffer: IOSurfaceRef, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(buffer: IOSurfaceRef) -> *mut c_void;
    fn IOSurfaceGetBytesPerRow(buffer: IOSurfaceRef) -> usize;
    fn IOSurfaceGetAllocSize(buffer: IOSurfaceRef) -> usize;
    fn IOSurfaceIsInUse(buffer: IOSurfaceRef) -> bool;
    #[cfg(test)]
    fn IOSurfaceGetPixelFormat(buffer: IOSurfaceRef) -> u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;

    fn CFNumberCreate(
        allocator: *const c_void,
        the_type: isize,
        value_ptr: *const c_void,
    ) -> CFTypeRef;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    fn CFRelease(cf: CFTypeRef);
}

struct IoSurfaceHandle {
    raw: IOSurfaceRef,
    bytes_per_row: usize,
    alloc_size: usize,
}

impl IoSurfaceHandle {
    fn new(width: u16, height: u16) -> Result<Self, RenderError> {
        let w = i32::from(width);
        let h = i32::from(height);
        if w <= 0 || h <= 0 {
            return Err(RenderError::SurfaceUnavailable);
        }
        let bpe: i32 = 4;
        // 16-byte row alignment matches IOSurface / GPU texture pitch alignment.
        let bpr_usize = (usize::from(width) * 4 + 15) & !15;
        let alloc_usize = bpr_usize
            .checked_mul(usize::from(height))
            .ok_or(RenderError::BackendFailure)?;
        let bpr = i32::try_from(bpr_usize).map_err(|_| RenderError::BackendFailure)?;
        let alloc_size = i32::try_from(alloc_usize).map_err(|_| RenderError::BackendFailure)?;
        let pixel_format = PIXEL_FORMAT_BGRA as i32;

        // SAFETY: All CFNumber / CFDictionary objects are created on this thread and
        // released unconditionally right after `IOSurfaceCreate` reads them.
        unsafe {
            let cf_num = |v: &i32| -> CFTypeRef {
                CFNumberCreate(
                    ptr::null(),
                    K_CF_NUMBER_SINT32_TYPE,
                    (v as *const i32).cast::<c_void>(),
                )
            };
            let vals = [
                cf_num(&w),
                cf_num(&h),
                cf_num(&bpe),
                cf_num(&bpr),
                cf_num(&alloc_size),
                cf_num(&pixel_format),
            ];
            let keys = [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfaceBytesPerRow,
                kIOSurfaceAllocSize,
                kIOSurfacePixelFormat,
            ];

            let mut raw = ptr::null_mut();
            if vals.iter().all(|p| !p.is_null()) {
                let dict = CFDictionaryCreate(
                    ptr::null(),
                    keys.as_ptr(),
                    vals.as_ptr(),
                    keys.len() as isize,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                if !dict.is_null() {
                    raw = IOSurfaceCreate(dict);
                    CFRelease(dict);
                }
            }
            for v in vals {
                if !v.is_null() {
                    CFRelease(v);
                }
            }

            if raw.is_null() {
                return Err(RenderError::BackendFailure);
            }
            let actual_bpr = IOSurfaceGetBytesPerRow(raw);
            let actual_alloc = IOSurfaceGetAllocSize(raw);
            if actual_bpr < usize::from(width) * 4
                || (actual_bpr & 3) != 0
                || actual_alloc < actual_bpr.saturating_mul(usize::from(height))
            {
                CFRelease(raw.cast());
                return Err(RenderError::BackendFailure);
            }
            Ok(Self {
                raw,
                bytes_per_row: actual_bpr,
                alloc_size: actual_alloc,
            })
        }
    }

    #[inline]
    fn is_in_use(&self) -> bool {
        // SAFETY: `self.raw` is a live `IOSurfaceRef` owned by `self`.
        unsafe { IOSurfaceIsInUse(self.raw) }
    }

    #[inline]
    fn as_any_object(&self) -> &AnyObject {
        // SAFETY: `IOSurfaceRef` is toll-free bridged to `IOSurface` (`NSObject`),
        // which `CALayer.setContents:` retains for the lifetime of the contents binding.
        unsafe { &*self.raw.cast::<AnyObject>() }
    }

    fn write_rgba_rect(
        &mut self,
        src_rgba: &[u8],
        src_stride_px: usize,
        rect: PhysicalRect,
    ) -> Result<(), RenderError> {
        if rect.is_empty() {
            return Ok(());
        }
        let dst_stride_px = self.bytes_per_row / 4;
        let needed_src = usize::from(rect.bottom())
            .checked_mul(src_stride_px)
            .and_then(|px| px.checked_mul(4))
            .ok_or(RenderError::BackendFailure)?;
        let needed_dst = usize::from(rect.bottom())
            .checked_mul(dst_stride_px)
            .ok_or(RenderError::BackendFailure)?;
        if src_rgba.len() < needed_src
            || self.alloc_size / 4 < needed_dst
            || usize::from(rect.right()) > src_stride_px
            || usize::from(rect.right()) > dst_stride_px
        {
            return Err(RenderError::BackendFailure);
        }
        // SAFETY: Lock before touching base address, validate pointer alignment and
        // length, then always unlock before returning.
        unsafe {
            if IOSurfaceLock(self.raw, 0, ptr::null_mut()) != 0 {
                return Err(RenderError::BackendFailure);
            }
            let base = IOSurfaceGetBaseAddress(self.raw);
            let res = if base.is_null() || ((base as usize) & 3) != 0 {
                Err(RenderError::BackendFailure)
            } else {
                let dst_u32 =
                    core::slice::from_raw_parts_mut(base.cast::<u32>(), self.alloc_size / 4);
                pack_rgba8888_rect_to_bgra8888_strided(
                    src_rgba,
                    src_stride_px,
                    dst_u32,
                    dst_stride_px,
                    rect,
                );
                Ok(())
            };
            let _ = IOSurfaceUnlock(self.raw, 0, ptr::null_mut());
            res
        }
    }
}

impl Drop for IoSurfaceHandle {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was created by `IOSurfaceCreate` and is uniquely owned.
        unsafe {
            CFRelease(self.raw.cast());
        }
    }
}

/// Pure ring-buffer damage tracker shared with unit tests so slot selection and
/// missed-frame damage union stay verified without requiring a live `NSWindow`.
struct DamageRing {
    pending: Vec<PhysicalRect>,
    last_presented: Option<usize>,
}

impl DamageRing {
    fn new() -> Self {
        Self {
            pending: Vec::with_capacity(MAX_RING_SLOTS),
            last_presented: None,
        }
    }

    fn reset(&mut self) {
        self.pending.clear();
        self.last_presented = None;
    }

    fn record_damage(&mut self, damage: PhysicalRect) {
        for rect in &mut self.pending {
            *rect = rect.union(damage);
        }
    }

    /// Select an idle slot index or signal that a new slot should be created (`None`).
    fn choose_slot(&self, mut is_in_use: impl FnMut(usize) -> bool) -> Option<usize> {
        for idx in 0..self.pending.len() {
            if Some(idx) != self.last_presented && !is_in_use(idx) {
                return Some(idx);
            }
        }
        if self.pending.len() < MAX_RING_SLOTS {
            return None;
        }
        let fallback = self
            .last_presented
            .map_or(0, |prev| (prev + 1) % self.pending.len());
        Some(fallback)
    }

    fn push_slot(&mut self, full: PhysicalRect) -> usize {
        let idx = self.pending.len();
        self.pending.push(full);
        idx
    }

    fn take_slot_damage(&mut self, idx: usize, full: PhysicalRect) -> PhysicalRect {
        let copy = self.pending[idx]
            .intersection(full)
            .unwrap_or(PhysicalRect::EMPTY);
        self.pending[idx] = PhysicalRect::EMPTY;
        self.last_presented = Some(idx);
        copy
    }
}

pub(super) struct MacIoSurfacePresenter {
    layer: Retained<CALayer>,
    root_layer: Retained<CALayer>,
    slots: Vec<IoSurfaceHandle>,
    ring: DamageRing,
    width: u16,
    height: u16,
}

impl MacIoSurfacePresenter {
    pub(super) fn new(window: &Arc<Window>) -> Result<Self, SoftbufferError> {
        let _mtm = MainThreadMarker::new().ok_or_else(|| {
            SoftbufferError::Surface("macOS CALayer presenter must run on the main thread".into())
        })?;
        let handle = window
            .window_handle()
            .map_err(|err| SoftbufferError::Surface(err.to_string()))?;
        let root_layer = match handle.as_raw() {
            RawWindowHandle::AppKit(appkit) => {
                // SAFETY: `AppKitWindowHandle::ns_view` is guaranteed valid for `window`.
                let view: &AnyObject = unsafe { appkit.ns_view.cast::<AnyObject>().as_ref() };
                let _: () = unsafe { msg_send![view, setWantsLayer: Bool::YES] };
                let layer: Option<Retained<CALayer>> = unsafe { msg_send![view, layer] };
                layer.ok_or_else(|| {
                    SoftbufferError::Surface("failed to attach backing CALayer to NSView".into())
                })?
            }
            _ => {
                return Err(SoftbufferError::Surface(
                    "expected AppKit window handle on macOS".into(),
                ));
            }
        };

        let layer = CALayer::new();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        layer.setOpaque(true);
        layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
        layer.setGeometryFlipped(true);
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        let initial_scale = root_layer.contentsScale();
        if initial_scale > 0.0 {
            layer.setContentsScale(initial_scale);
        }
        layer.setFrame(root_layer.bounds());
        root_layer.addSublayer(&layer);
        CATransaction::commit();

        Ok(Self {
            layer,
            root_layer,
            slots: Vec::with_capacity(MAX_RING_SLOTS),
            ring: DamageRing::new(),
            width: 0,
            height: 0,
        })
    }

    pub(super) fn present(
        &mut self,
        src_rgba: &[u8],
        phys_w: u16,
        phys_h: u16,
        cur_damage: PhysicalRect,
    ) -> Result<(), RenderError> {
        if phys_w == 0 || phys_h == 0 {
            return Err(RenderError::SurfaceUnavailable);
        }
        let full = PhysicalRect::from_size(phys_w, phys_h);
        if self.width != phys_w || self.height != phys_h {
            self.slots.clear();
            self.ring.reset();
            self.width = phys_w;
            self.height = phys_h;
        }

        self.ring.record_damage(cur_damage);
        let slot_idx = match self.ring.choose_slot(|idx| self.slots[idx].is_in_use()) {
            Some(idx) => idx,
            None => {
                let surface = IoSurfaceHandle::new(phys_w, phys_h)?;
                let idx = self.ring.push_slot(full);
                self.slots.push(surface);
                idx
            }
        };

        let copy_rect = self.ring.take_slot_damage(slot_idx, full);
        self.slots[slot_idx].write_rgba_rect(src_rgba, usize::from(phys_w), copy_rect)?;

        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let bounds = self.root_layer.bounds();
        let scale = self.root_layer.contentsScale();
        if scale > 0.0 && self.layer.contentsScale() != scale {
            self.layer.setContentsScale(scale);
        }
        if self.layer.frame() != bounds {
            self.layer.setFrame(bounds);
        }
        // SAFETY: `IOSurfaceRef` is a valid `CALayer.contents` object and retained by CoreAnimation.
        unsafe {
            self.layer
                .setContents(Some(self.slots[slot_idx].as_any_object()));
        }
        CATransaction::commit();
        Ok(())
    }
}

impl Drop for MacIoSurfacePresenter {
    fn drop(&mut self) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        unsafe {
            self.layer.setContents(None);
        }
        self.layer.removeFromSuperlayer();
        CATransaction::commit();
    }
}

/// Pack RGBA8888 byte pixels (`[R, G, B, A]`) inside `rect` into a strided
/// macOS `'BGRA'` `u32` buffer (`0xFFRRGGBB` -> `[B, G, R, 0xFF]` on little-endian)
/// without allocating.
#[inline]
pub(crate) fn pack_rgba8888_rect_to_bgra8888_strided(
    src: &[u8],
    src_stride_px: usize,
    dst: &mut [u32],
    dst_stride_px: usize,
    rect: PhysicalRect,
) {
    if rect.is_empty() || src_stride_px == 0 || dst_stride_px == 0 {
        return;
    }
    let x0 = usize::from(rect.x());
    let y0 = usize::from(rect.y());
    let x1 = usize::from(rect.right());
    let y1 = usize::from(rect.bottom());
    if x0 == 0 && x1 == src_stride_px && src_stride_px == dst_stride_px {
        let px_start = y0 * src_stride_px;
        let px_end = y1 * src_stride_px;
        pack_rgba8888_to_bgra8888_opaque(
            &src[px_start * 4..px_end * 4],
            &mut dst[px_start..px_end],
        );
        return;
    }
    for row in y0..y1 {
        let src_start = (row * src_stride_px + x0) * 4;
        let src_end = (row * src_stride_px + x1) * 4;
        let dst_start = row * dst_stride_px + x0;
        let dst_end = row * dst_stride_px + x1;
        pack_rgba8888_to_bgra8888_opaque(&src[src_start..src_end], &mut dst[dst_start..dst_end]);
    }
}

#[inline]
pub(crate) fn pack_rgba8888_to_bgra8888_opaque(src: &[u8], dst: &mut [u32]) {
    let mut src_chunks = src.chunks_exact(16);
    let mut dst_chunks = dst.chunks_exact_mut(4);
    for (s, d) in (&mut src_chunks).zip(&mut dst_chunks) {
        d[0] = (u32::from_be_bytes([s[0], s[1], s[2], s[3]]) >> 8) | 0xFF00_0000;
        d[1] = (u32::from_be_bytes([s[4], s[5], s[6], s[7]]) >> 8) | 0xFF00_0000;
        d[2] = (u32::from_be_bytes([s[8], s[9], s[10], s[11]]) >> 8) | 0xFF00_0000;
        d[3] = (u32::from_be_bytes([s[12], s[13], s[14], s[15]]) >> 8) | 0xFF00_0000;
    }
    for (s, d) in src_chunks
        .remainder()
        .chunks_exact(4)
        .zip(dst_chunks.into_remainder().iter_mut())
    {
        *d = (u32::from_be_bytes([s[0], s[1], s[2], s[3]]) >> 8) | 0xFF00_0000;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iosurface_create_partial_pack_and_readback_matches_bgra_layout() {
        let mut handle = IoSurfaceHandle::new(10, 6).expect("create macOS IOSurface");
        let fmt = unsafe { IOSurfaceGetPixelFormat(handle.raw) };
        assert_eq!(fmt, PIXEL_FORMAT_BGRA);
        assert!(handle.bytes_per_row >= 40);

        let mut src = alloc::vec![0u8; 10 * 6 * 4];
        // Pixel (3, 2) = RGBA(0x12, 0x34, 0x56, 0x80)
        let p = (2 * 10 + 3) * 4;
        src[p..p + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0x80]);
        // Pixel (4, 2) = RGBA(0xAA, 0xBB, 0xCC, 0xFF)
        let q = (2 * 10 + 4) * 4;
        src[q..q + 4].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xFF]);

        let rect = PhysicalRect::new(3, 2, 2, 1).unwrap();
        handle
            .write_rgba_rect(&src, 10, rect)
            .expect("write partial damage rect");

        unsafe {
            assert_eq!(IOSurfaceLock(handle.raw, 1, ptr::null_mut()), 0);
            let base = IOSurfaceGetBaseAddress(handle.raw).cast::<u8>();
            let bpr = handle.bytes_per_row;
            let row2 = core::slice::from_raw_parts(base.add(2 * bpr), bpr);
            // Untouched neighbor (2, 2) stays zeroed.
            assert_eq!(&row2[2 * 4..3 * 4], &[0, 0, 0, 0]);
            // Written pixels are BGRA with opaque alpha 0xFF.
            assert_eq!(&row2[3 * 4..4 * 4], &[0x56, 0x34, 0x12, 0xFF]);
            assert_eq!(&row2[4 * 4..5 * 4], &[0xCC, 0xBB, 0xAA, 0xFF]);
            assert_eq!(&row2[5 * 4..6 * 4], &[0, 0, 0, 0]);
            assert_eq!(IOSurfaceUnlock(handle.raw, 1, ptr::null_mut()), 0);
        }
    }

    #[test]
    fn ring_damage_accumulation_covers_missed_frames_without_full_repack() {
        let full = PhysicalRect::from_size(3840, 2160);
        let d_a = PhysicalRect::new(100, 100, 640, 480).unwrap();
        let d_b = PhysicalRect::new(200, 200, 640, 480).unwrap();
        let mut ring = DamageRing::new();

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

        // Frame 2: slot 0 is idle -> reuses slot 0, packs ONLY d_b ∪ d_a (never full 3840x2160!).
        ring.record_damage(d_a);
        assert_eq!(ring.choose_slot(|_| false), Some(0));
        assert_eq!(ring.take_slot_damage(0, full), d_b.union(d_a));

        // Frame 3: slot 1 is idle -> reuses slot 1, packs ONLY d_a (from frame 2) ∪ d_a (frame 3) = d_a!
        ring.record_damage(d_a);
        assert_eq!(ring.choose_slot(|_| false), Some(1));
        assert_eq!(ring.take_slot_damage(1, full), d_a);
    }
}
