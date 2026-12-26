# Porting a display and input backend {#porting-a-display-and-input-backend}

`mirui` separates the scene graph, layout engine, and reactive models from platform hardware through four orthogonal boundaries:
- **`Surface`**: reports display metrics (`DisplayInfo`), drains input events (`InputEvent`), and flushes damaged physical-pixel rectangles (`PhysicalRect`);
- **`FramebufferAccess` & `RendererFactory`**: exposes single or rotating CPU framebuffers to `SwRendererFactory` (with automatic scroll pixel-copy and dirty-region mirroring) or binds a custom GPU renderer;
- **`RenderEngine` & `compose_backend!`**: routes supported operations to 2D DMA blitters (`STM32 DMA2D`, `NXP PXP`) or 2.5D vector GPUs (`VeriSilicon VG-Lite`, with runtime `vg_lite_query_feature` capability checks) while falling back to the software rasterizer only for unsupported features;
- **`set_clock`, `Storage`, and `AudioSink`**: connects bare-metal timers, flash key-value stores, and I2S/DMA audio buffers on `no_std`.

<MiruiSnippet recipe="porting-inspector" label="Surface & Dirty Window" file="recipes.rs" height="220px">

<template #exercise>

Click `Touch Tap` or `Rotary +1` to move the damaged `PhysicalRect` window, or toggle `RGB565 (2B)` / `RGBA8 (4B)` to see how `flush(area)` computes the exact `CASET` / `RASET` column/row bounds and transfer byte count.

</template>

</MiruiSnippet>

<ArchFlow kind="porting-dma-vsync" />

| Goal | Jump to |
| --- | --- |
| Pick the right porting tier for your board | [Choosing a porting tier](#choosing-a-porting-tier) |
| Bring up an SPI LCD (`ST7735` / `ILI9341` / `GC9A01`) fast | [Tier 1: `FramebufSurface`](#tier-1-callback-framebuffer) |
| Render without a full framebuffer or drive zero-copy DMA (`BandSurface` & `PixelTransport`) | [Band rendering & `PixelTransport` DMA](#band-surface-and-pixel-transport) |
| Wire double-buffered SDRAM / DMA scanout | [Tier 2: `Surface` & `FramebufferAccess`](#tier-2-custom-surface-and-framebuffer) |
| Connect touch, rotary encoders, or hardware keys | [Input wiring](#wiring-touch-rotary-and-keys) |
| Offload blits or vector paths to DMA2D / PXP / VG-Lite | [Tier 3: `compose_backend!`](#tier-3-hardware-acceleration) |
| Hook `no_std` clocks, flash persistence, and I2S audio | [Clocks, storage, and audio](#clocks-storage-and-audio) |

---

## Choosing a porting tier {#choosing-a-porting-tier}

Pick the lightest tier that matches your display controller and memory architecture:

| Tier | Typical Target | What You Implement | Framebuffer Ownership | Input & Hardware Acceleration |
| --- | --- | --- | --- | --- |
| **Tier 1 · Callback Framebuffer / Band Strip** | SPI / QSPI / I2C LCD (`ST7789`, `ST7735`, `GC9A01`, `ILI9341`) | Pass one `\|buf, area: PhysicalRect\|` closure or `PixelTransport` to `FramebufSurface` / `BandSurface` | `FramebufSurface` owns `Vec<u8>` or caller-owned static storage (`from_buffer`); `BandSurface` uses a small strip buffer (`16–40` lines) | Attach `.input(...)`, use `ping_pong` zero-copy DMA, or upgrade to Tier 2 for custom hardware loops |
| **Tier 2 · Custom `Surface` + `FramebufferAccess` / `BandAccess`** | Static BSS DMA buffers, RTOS (`NuttX`, `Vela`, `Zephyr`, `FreeRTOS`), Linux `fbdev` / `DRM` | `Surface` + `FramebufferAccess` (or `BandAccess` for strip rendering) | Caller-owned static array, mmap region, or DMA scanout ring | Full `poll_event()` queue (`Pointer`, `Rotary`, `Key`, `Wheel`) + Age-2 `DoubleBuffered` or automatic multi-buffer dirty mirroring |
| **Tier 3 · 2D Blitter / VG-Lite Vector GPU** | 2D DMA blitters (`STM32 DMA2D`, `NXP PXP`) or 2.5D vector GPUs (`VG-Lite` with `vg_lite_query_feature`) | `RenderEngine<SwRenderer>` + `compose_backend!` + `FullFrameFactory` / `RendererFactory` (or full `Renderer`) | Shared with `SwRenderer` or device-owned `BackendTarget` | Hardware-accelerated rects, blits, or Bézier paths (`vg_lite_draw`) with per-command software fallback |

---

## Tier 1: Bring up an SPI panel with `FramebufSurface` {#tier-1-callback-framebuffer}

If your board has an allocator (`extern crate alloc`) and pushes pixels to an external display controller over SPI or 8080 parallel bus, `FramebufSurface` gets a panel running without implementing any traits.

### Pixel formats and SPI byte order {#pixel-formats-and-spi-byte-order}

Most SPI LCD controllers (`ST7789`, `ST7735`, `GC9A01`, `ILI9341`) expect 16-bit RGB565 pixels transmitted **MSB first** (big-endian), whereas ARM Cortex-M and RISC-V MCUs are little-endian. Choose `ColorFormat::RGB565Swapped` so `SwRenderer` writes byte-swapped RGB565 directly during rasterization—your SPI DMA transfer can then stream the slice without a byte-swapping loop:

| `ColorFormat` | Bytes / Pixel | Memory Layout | Typical Panel / Bus |
| --- | --- | --- | --- |
| `RGB565Swapped` | `2` | `[msb, lsb]` (big-endian RGB565) | SPI / QSPI panels (`ST7789`, `GC9A01`, `ILI9341`) on little-endian MCUs |
| `RGB565` | `2` | `[lsb, msb]` (native little-endian) | Parallel RGB / LTDC / MIPI DSI / Linux `fbdev` 16-bpp |
| `RGB888` | `3` | `[r, g, b]` packed | 24-bit parallel RGB or MIPI DSI |
| `RGBA8888` | `4` | `[r, g, b, a]` | Desktop / Web Canvas / GPU upload targets |
| `BGRA8888` | `4` | `[b, g, r, a]` | DRM / X11 / Windows native scanout buffers |

### Slicing the dirty rectangle for `CASET` / `RASET` {#slicing-the-dirty-rectangle-for-caset-raset}

During `app.render_dirty()` (or `app.tick()`), `FramebufSurface` invokes your callback once per damaged physical rectangle (`area: PhysicalRect`). Note that `buf` is the **full** `W × H` framebuffer with row stride `W * bpp` bytes; when `area.width() < W`, copy or DMA each row slice of the sub-window:

```rust
use mirui::prelude::*;
use mirui::render::texture::ColorFormat;
use mirui::surface::{RedrawStrategy, framebuf::FramebufSurface};
use mirui::types::PhysicalRect;

const W: u16 = 240;
const H: u16 = 240;
const BPP: usize = ColorFormat::RGB565Swapped.bytes_per_pixel(); // 2
const STRIDE: usize = W as usize * BPP;

let surface = FramebufSurface::builder(
    W,
    H,
    |buf: &[u8], area: PhysicalRect| {
        if area.is_empty() {
            return;
        }
        let x0 = area.x();
        let y0 = area.y();
        let w = area.width();
        let h = area.height();
        let x1 = x0 + w - 1;
        let y1 = y0 + h - 1;

        // 1. Send CASET (0x2A): [(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8]
        // 2. Send RASET (0x2B): [(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8]
        // 3. Send RAMWR (0x2C) and stream the window bytes:
        if x0 == 0 && w == W {
            // Full-width dirty band: stream one contiguous slice over SPI DMA.
            let start = y0 as usize * STRIDE;
            let end = (y0 + h) as usize * STRIDE;
            let _contiguous = &buf[start..end];
        } else {
            // Sub-width dirty box: advance by STRIDE for each row.
            for row in y0..(y0 + h) {
                let offset = row as usize * STRIDE + x0 as usize * BPP;
                let _slice = &buf[offset..offset + w as usize * BPP];
            }
        }
        let _ = (x1, y1);
    },
)
.format(ColorFormat::RGB565Swapped)
// Coalesce sparse dirty rects into one bounding box when SPI CS/command overhead is high:
.redraw_strategy(RedrawStrategy::BoundingBox)
.build();

let mut app = App::new(surface);
let _root = app.spawn_root().id();
app.render().unwrap();
```

---

## Band rendering & `PixelTransport` zero-copy DMA {#band-surface-and-pixel-transport}

When a full-screen framebuffer does not fit in on-chip SRAM (for example, a `360×360` RGB565 panel requires `253 KiB`, exceeding an ESP32-C3 or compact Cortex-M's SRAM budget) or when you want ownership-transferring DMA without copying pixels into driver bounce buffers, use `BandSurface`, `BandAccess`, and `PixelTransport`:

### Bounded-strip rendering (`BandSurface` & `BandAccess`) {#band-surface}

`BandSurface` implements `Surface` and `BandAccess` (`band_capacity_pixels`, `acquire_band`, `submit_band`) and pairs automatically with `SwBandRendererFactory` (`BandRendererMaker` + `present_band_frame`). Each physical dirty region is partitioned into disjoint strips that fit inside the caller-supplied strip buffer (e.g., 16–40 scanlines):

- **`BandSurface::single(storage, w, h, format, flush_cb)`**: synchronous single-strip surface backed by caller-owned storage (`&mut [u8]` or `[u8; N]`, zero heap allocation). Unlike `FramebufSurface`, the slice passed to `flush_cb` is **tightly packed for `area` only** (`area.width() * area.height() * bpp` bytes, byte `0` at `(area.x(), area.y())`), so you set `CASET`/`RASET` to `area` and transmit the entire slice in one contiguous SPI write.
- **`BandSurface::with_transport(buf, w, h, format, transport)`**: single-strip zero-copy DMA backed by a `PixelTransport<Buf>`.
- **`BandSurface::ping_pong(buf_a, buf_b, w, h, format, transport)`**: double-buffered ping-pong DMA strips that overlap CPU rasterization of strip `k` into one buffer with hardware DMA transmission of strip `k - 1` from the other buffer.

Because no complete CPU framebuffer is retained across strips, `SwBandRendererFactory` reports `supports_scroll_blit() == false` and `supports_snapshot() == false` (panels keep prior pixels in display GRAM, so `persistence()` stays `BackbufferPersistence::Persistent` and only dirty regions are striped).

### Zero-copy DMA (`PixelTransport`, `TransferFrame`) & Age-2 `FramebufSurface` {#pixel-transport-and-age2}

`mirui::surface::transport::PixelTransport<Buf>` is shared by both `BandSurface` and `FramebufSurface`:

- **`buffer_slice` / `buffer_slice_mut`** live on the transport trait itself so hardware DMA buffer types work directly without orphan-rule wrappers.
- **`start(&mut self, buf: Buf, frame: TransferFrame<'_>)`** takes ownership of `Buf` and initiates DMA using `frame` (`format`, `buffer_rect`, `stride_bytes`, `regions`, plus helpers `packed_len()`, `contiguous_range(rect)`, `contiguous_row_band()`, and zero-allocation `row_ranges(rect)`). Clean D-Cache over `frame.regions` (or `contiguous_row_band()`) inside `start()` on cached MCUs, and ensure `Self::Transfer::drop` cancels or awaits hardware completion before releasing `Buf`.
- **`wait(&mut self, transfer)`** returns `Buf` once the bus transfer finishes; optional non-blocking **`is_done(&self, transfer)`** is polled by `Surface::frame_end()` so idle frames de-assert chip-select without stalling overlapping transfers.
- **`FramebufSurface` zero-copy constructors**:
  - `FramebufSurface::from_buffer(storage, w, h, format, flush_cb)` — zero-heap static buffer with a synchronous flush callback;
  - `FramebufSurface::with_transport(buf, w, h, format, transport)` — single-slot DMA framebuffer (defaults to `BackbufferPersistence::Persistent`; call `.persistence(BackbufferPersistence::DoubleBuffered)` if `transport` holds a second front scanout buffer);
  - `FramebufSurface::ping_pong(buf_a, buf_b, w, h, format, transport)` — two-slot zero-copy ping-pong DMA / scanout defaulting to **`BackbufferPersistence::DoubleBuffered` (buffer age 2)**: `App` automatically repaints the union of the previous and current frame's dirty regions into the newly acquired slot so CPU rendering of frame `N + 1` overlaps hardware transfer of frame `N` with zero inter-buffer mirror copies (call `.transient()` for VSync-paced triple buffering).

```rust
use mirui::prelude::*;
use mirui::render::RenderError;
use mirui::render::texture::ColorFormat;
use mirui::surface::band::BandSurface;
use mirui::surface::transport::{PixelTransport, TransferFrame};

const W: u16 = 240;
const H: u16 = 240;
const BAND_LINES: usize = 20;
const BAND_BYTES: usize = W as usize * BAND_LINES * 2; // 9.6 KiB per strip

#[repr(C, align(32))]
struct DmaBandBuf([u8; BAND_BYTES]);

struct SpiDmaTransport;

impl PixelTransport<DmaBandBuf> for SpiDmaTransport {
    type Transfer = DmaBandBuf;

    fn buffer_slice(buf: &DmaBandBuf) -> &[u8] {
        &buf.0
    }

    fn buffer_slice_mut(buf: &mut DmaBandBuf) -> &mut [u8] {
        &mut buf.0
    }

    fn start(
        &mut self,
        buf: DmaBandBuf,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (DmaBandBuf, RenderError)> {
        // Band surfaces always provide a single tightly packed region from offset 0:
        if let Some(len) = frame.packed_len() {
            let _bytes = &buf.0[..len];
            // Clean D-Cache, program CASET/RASET to `frame.buffer_rect`, and start SPI DMA.
        }
        Ok(buf)
    }

    fn wait(&mut self, transfer: Self::Transfer) -> Result<DmaBandBuf, (DmaBandBuf, RenderError)> {
        // Await SPI DMA completion interrupt before handing the strip back to the CPU.
        Ok(transfer)
    }
}

let surface = BandSurface::ping_pong(
    DmaBandBuf([0; BAND_BYTES]),
    DmaBandBuf([0; BAND_BYTES]),
    W,
    H,
    ColorFormat::RGB565Swapped,
    SpiDmaTransport,
)
.build()
.unwrap();

let mut app = App::new(surface);
let _root = app.spawn_root().id();
app.render().unwrap();
```

---

## Tier 2: Implement `Surface` and `FramebufferAccess` {#tier-2-custom-surface-and-framebuffer}

When you need to:
1. Place the framebuffer in a **static BSS / SRAM / PSRAM section** (32-byte aligned for DMA & cache lines, with zero heap allocation);
2. Deliver touch, rotary encoder, or keypad events from `poll_event()`;
3. Coordinate **begin / flush / end** transactions with an asynchronous DMA channel or VSync interrupt; or
4. Rotate across **double or triple scanout buffers**,

implement `Surface` and `FramebufferAccess` directly on your board struct. Because `SwRendererFactory` provides a blanket implementation for every `B: FramebufferAccess`, `App::new(your_surface)` works out of the box. `Surface` and `RendererFactory` also provide a default no-op `visit_caches` method, so surfaces without internal caches need no extra cache-inspection trait impl.

```rust
use mirui::prelude::*;
use mirui::render::RenderError;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::{
    BackbufferPersistence, DisplayInfo, FramebufferAccess, InputEvent, RedrawStrategy,
    SafeAreaInsets, Surface,
};
use mirui::types::{Fixed, PhysicalRect};

const PHYS_W: u16 = 240;
const PHYS_H: u16 = 280;
const FB_LEN: usize = PHYS_W as usize * PHYS_H as usize * 2;

#[repr(C, align(32))]
pub struct AlignedFb(pub [u8; FB_LEN]);

pub struct BoardSurface {
    fb: AlignedFb,
    pending_events: [Option<InputEvent>; 8],
    event_head: usize,
    event_len: usize,
    dirty_count: u32,
}

impl BoardSurface {
    pub const fn new() -> Self {
        Self {
            fb: AlignedFb([0; FB_LEN]),
            pending_events: [const { None }; 8],
            event_head: 0,
            event_len: 0,
            dirty_count: 0,
        }
    }

    pub fn push_input(&mut self, event: InputEvent) {
        if self.event_len < self.pending_events.len() {
            let slot = (self.event_head + self.event_len) % self.pending_events.len();
            self.pending_events[slot] = Some(event);
            self.event_len += 1;
        }
    }
}

impl Surface for BoardSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(PHYS_W, PHYS_H, Fixed::ONE, ColorFormat::RGB565Swapped)
    }

    fn physical_size(&self) -> (u32, u32) {
        (u32::from(PHYS_W), u32::from(PHYS_H))
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        // Keep root UI clear of rounded watch corners or camera cutouts:
        SafeAreaInsets {
            top: Fixed::from_int(12),
            right: Fixed::ZERO,
            bottom: Fixed::from_int(12),
            left: Fixed::ZERO,
        }
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        // Wait for any previous async SPI DMA transfer to finish before mutating or flushing.
        Ok(())
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        if !area.is_empty() {
            self.dirty_count += 1;
            // Clean D-Cache for `area` rows and start SPI/QSPI DMA transfer.
        }
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        // Commit the frame (e.g. deassert CS or trigger panel refresh).
        Ok(())
    }

    fn abort_flush(&mut self) {
        // Called if rendering fails mid-frame; pending damage is retained by App.
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        if self.event_len == 0 {
            return None;
        }
        let event = self.pending_events[self.event_head].take();
        self.event_head = (self.event_head + 1) % self.pending_events.len();
        self.event_len -= 1;
        event
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        RedrawStrategy::Adaptive
    }
}

impl FramebufferAccess for BoardSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.fb.0,
            PHYS_W,
            PHYS_H,
            ColorFormat::RGB565Swapped,
        )
        .expect("static buffer matches PHYS_W * PHYS_H * 2")
    }
}

let mut app = App::new(BoardSurface::new());
let _root = app.spawn_root().id();
app.render().unwrap();
```

### Affine software rendering {#affine-software-rendering}

On `no_std` targets, `SwRendererFactory::platform_default()` (used by `App::new(surface)` and `App::builder(surface).build()`) defaults to the 2D affine rasterizer so 3D projection code is dead-code-eliminated from MCU flash. On `std` desktop targets it defaults to projective 3D rendering. Use `App::builder(surface).affine().build()` to explicitly select 2D affine mode on any target, or `App::builder(surface).projective().build()` to enable 3D projection on `no_std`. Rotation, scale, translation and explicit quads remain available in affine mode; a non-identity `DrawRequest::projective` is rejected during routing with `RenderError::Unsupported(RenderFeature::ProjectiveGeometry)`.

Use the full renderer for perspective effects or scripts that can introduce
them. Software offscreen targets and fallback regions inherit the selection.
A custom renderer wrapper should forward `Renderer::software_rasterizer()`.

### Double-buffered scanout and automatic mirroring {#double-buffered-scanout-and-mirroring}

When driving a parallel RGB / LTDC / MIPI DSI / Linux DRM controller that scans out directly from RAM, writing into the currently scanned buffer causes tearing. With two buffers (`front` being scanned by the display controller and `back` being drawn by `mirui`), partial redraws require keeping both buffers in sync.

You do **not** need to copy the entire screen on every frame or manually track dirty rectangles. Override `Surface::buffer_count` to return `2` and `FramebufferAccess::all_buffers` to return `[completed_draw_buffer, inactive_mirror_buffer]` after `end_flush()` swaps the buffers. `SwRendererFactory::mirror_buffers` will automatically:
1. Apply any in-place scroll pixel shifts (`plan.shifts`) to the inactive buffer first;
2. Copy only the redrawn physical rectangles (`redraw`) from the just-completed buffer into the inactive buffer.

<ArchFlow kind="double-buffer-mirror" />

```rust
use alloc::{vec, vec::Vec};
use mirui::render::RenderError;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::{DisplayInfo, FramebufferAccess, InputEvent, Surface};
use mirui::types::{Fixed, PhysicalRect};

const W: u16 = 320;
const H: u16 = 240;
const LEN: usize = W as usize * H as usize * 2;

pub struct DoubleBufferedSurface {
    buffers: [[u8; LEN]; 2],
    draw_index: usize,
    last_presented: usize,
}

impl Surface for DoubleBufferedSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(W, H, Fixed::ONE, ColorFormat::RGB565)
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        // Flip scanout to `self.draw_index` at VSync, then switch the writable slot:
        self.last_presented = self.draw_index;
        self.draw_index ^= 1;
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }

    fn buffer_count(&self) -> usize {
        2
    }
}

impl FramebufferAccess for DoubleBufferedSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.buffers[self.draw_index],
            W,
            H,
            ColorFormat::RGB565,
        )
        .unwrap()
    }

    fn all_buffers(&mut self) -> Vec<Texture<'_>> {
        // Called right after `end_flush()` succeeds:
        // The completed frame (`last_presented`) MUST come first, followed by writable inactive buffers.
        let (first, second) = self.buffers.split_at_mut(1);
        let (completed, inactive) = if self.last_presented == 0 {
            (&mut first[0], &mut second[0])
        } else {
            (&mut second[0], &mut first[0])
        };
        vec![
            Texture::new(completed, W, H, ColorFormat::RGB565).unwrap(),
            Texture::new(inactive, W, H, ColorFormat::RGB565).unwrap(),
        ]
    }
}
```

### D-Cache coherency and DMA tearing prevention {#dcache-coherency-and-dma}

On MCUs with a data cache (such as **ARM Cortex-M7**, **Cortex-A**, or cached **RISC-V** cores), CPU software rasterization writes into the CPU's D-Cache, while SPI DMA, LTDC, and DMA2D access physical SRAM/PSRAM directly over the bus matrix. Follow these three cache-maintenance rules to prevent stale horizontal lines or corrupted blends:

| Transition | Required Barrier | Why |
| --- | --- | --- |
| **CPU `SwRenderer` → SPI / LTDC DMA read** | **Clean D-Cache** (`SCB_CleanDCache_by_Addr`) over the dirty `PhysicalRect` span before starting DMA | Flushes dirty cache lines out to SRAM so the DMA controller does not transmit stale bytes |
| **CPU `SwRenderer` → 2D Accelerator (`DMA2D` / `PXP`)** | **Clean & Invalidate D-Cache** (`SCB_CleanInvalidateDCache_by_Addr`) in `RenderEngine::begin` | Ensures hardware sees previous CPU pixels AND discards CPU cache lines that hardware is about to overwrite |
| **2D Accelerator (`DMA2D`) → CPU `SwRenderer`** | Wait for hardware transfer-complete IRQ/flag in `RenderEngine::end` + memory barrier (`dmb`) | Prevents the CPU from reading or writing the same pixel rows while the 2D engine is still active |

---

## Wiring touch, rotary encoders, and hardware keys {#wiring-touch-rotary-and-keys}

`Surface::poll_event(&mut self)` drains one `InputEvent` at a time until it returns `None`. All spatial coordinates (`PointerDown`, `PointerMove`, `PointerUp`, `Wheel`) are in **logical pixels** (`0..display_info().width`, `0..display_info().height`) represented as `Fixed`:
- If `display_info().scale` is `Fixed::ONE` (`1.0`), convert raw touch controller integers directly with `Fixed::from_int(raw_x)`;
- If `scale` is `2.0` (for example, a `480×480` physical panel configured as a `240×240` logical viewport), divide physical touch coordinates by `scale`: `Fixed::from_int(raw_x) / scale`.

### Panel rotation (`MADCTL`) and touch coordinate transforms {#panel-rotation-and-touch-mapping}

When a panel is rotated in hardware via its `MADCTL (0x36)` register (`MV`, `MX`, `MY` bits), the touch controller often still reports coordinates in the sensor's native portrait orientation. Transform `(raw_x, raw_y)` into logical `(x, y)` before constructing `InputEvent`:

| Rotation | `MADCTL` Bits | Logical `(W, H)` | Touch Coordinate Transform `(raw_x, raw_y) -> (x, y)` |
| --- | --- | --- | --- |
| **0° (Portrait)** | `0x00` | `(PHYS_W, PHYS_H)` | `(raw_x, raw_y)` |
| **90° Clockwise** | `MV \| MX` (`0x60`) | `(PHYS_H, PHYS_W)` | `(raw_y, PHYS_W - 1 - raw_x)` |
| **180° Inverted** | `MX \| MY` (`0xC0`) | `(PHYS_W, PHYS_H)` | `(PHYS_W - 1 - raw_x, PHYS_H - 1 - raw_y)` |
| **270° Clockwise** | `MV \| MY` (`0xA0`) | `(PHYS_H, PHYS_W)` | `(PHYS_H - 1 - raw_y, raw_x)` |

```rust
use mirui::input::event::input::{
    InputEvent, KEY_HW_BUTTON_0, KEY_RETURN, KEY_ROTARY_PRESS, Key, PointerKind, Rotary,
};
use mirui::types::Fixed;

/// Capacitive touch sample (e.g. FT6336 / CST816 / GT911).
pub fn map_touch_sample(touching: bool, was_touching: bool, x: i32, y: i32) -> Option<InputEvent> {
    let x = Fixed::from_int(x);
    let y = Fixed::from_int(y);
    match (was_touching, touching) {
        (false, true) => Some(InputEvent::PointerDown {
            kind: PointerKind::Touch,
            id: 0,
            x,
            y,
        }),
        (true, true) => Some(InputEvent::PointerMove {
            kind: PointerKind::Touch,
            id: 0,
            x,
            y,
        }),
        (true, false) => Some(InputEvent::PointerUp {
            kind: PointerKind::Touch,
            id: 0,
            x,
            y,
        }),
        (false, false) => None,
    }
}

/// Detent delta from a quadrature encoder or smart-watch crown (+1 clockwise, -1 counter-clockwise).
pub fn map_rotary_detent(delta: i16) -> InputEvent {
    Rotary { id: 0, delta }.into()
}

/// Crown push button or side GPIO hardware button (`0..N`).
pub fn map_hw_button(button_index: u32, pressed: bool) -> InputEvent {
    let code = if button_index == 0 {
        KEY_ROTARY_PRESS
    } else {
        KEY_HW_BUTTON_0 + (button_index - 1)
    };
    Key {
        code,
        physical: None,
        pressed,
        modifiers: None,
        repeat: Some(false),
    }
    .into()
}

/// Standard navigation / confirm key for keypad-driven UIs.
pub fn map_enter_key(pressed: bool) -> InputEvent {
    Key {
        code: KEY_RETURN,
        physical: None,
        pressed,
        modifiers: None,
        repeat: Some(false),
    }
    .into()
}
```

### Lock-free ISR-to-UI event queue {#lock-free-isr-event-queue}

Never call `App` methods inside a hardware interrupt service routine (ISR). Instead, push compact raw samples from your GPIO / I2C / timer ISR into a single-producer single-consumer (SPSC) ring buffer (or `critical_section`-guarded queue), wake the main thread, and drain them inside `Surface::poll_event()`:

```rust
use core::sync::atomic::{AtomicUsize, Ordering};
use mirui::input::event::input::{InputEvent, KEY_ROTARY_PRESS, Key, Rotary};

#[derive(Clone, Copy)]
pub enum RawIrqEvent {
    RotaryStep(i16),
    CrownPress(bool),
}

pub struct IsrRing<const N: usize> {
    slots: [core::cell::UnsafeCell<Option<RawIrqEvent>>; N],
    head: AtomicUsize,
    tail: AtomicUsize,
}

unsafe impl<const N: usize> Sync for IsrRing<N> {}

impl<const N: usize> IsrRing<N> {
    pub const fn new() -> Self {
        Self {
            slots: [const { core::cell::UnsafeCell::new(None) }; N],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Called from GPIO / quadrature encoder ISR (single producer):
    pub fn push_from_isr(&self, ev: RawIrqEvent) -> bool {
        let tail = self.tail.load(Ordering::Relaxed);
        let next = (tail + 1) % N;
        if next == self.head.load(Ordering::Acquire) {
            return false; // Queue full
        }
        unsafe { *self.slots[tail].get() = Some(ev) };
        self.tail.store(next, Ordering::Release);
        true
    }

    /// Called inside `Surface::poll_event(&mut self)` on the UI thread (single consumer):
    pub fn pop_for_surface(&self) -> Option<InputEvent> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        let raw = unsafe { (*self.slots[head].get()).take() }?;
        self.head.store((head + 1) % N, Ordering::Release);
        Some(match raw {
            RawIrqEvent::RotaryStep(delta) => Rotary { id: 0, delta }.into(),
            RawIrqEvent::CrownPress(pressed) => Key {
                code: KEY_ROTARY_PRESS,
                physical: None,
                pressed,
                modifiers: None,
                repeat: Some(false),
            }
            .into(),
        })
    }
}
```

### Lifecycle and memory-pressure hooks {#lifecycle-and-memory-pressure-hooks}

- **Suspend & Resume**: Enqueue `InputEvent::AppSuspend` before powering down the display or entering deep sleep, and `InputEvent::AppResume` after waking up. `App` automatically cancels in-flight pointer drags/gestures and triggers `PersistencePlugin` save hooks on suspend.
- **Memory warnings**: When heap headroom runs low, call `app.handle_memory_warning()` to trim reconstructible text-shaping, path-placement, and offscreen caches without losing application state.

---

## Tier 3: 2D blitters and 2.5D vector GPUs (`compose_backend!`) {#tier-3-hardware-acceleration}

Embedded graphics accelerators fall into two distinct capability classes, and `RenderEngine<T>` + `compose_backend!` handles both without forcing you to reimplement unsupported operations:

| Accelerator Class | Typical IP / SoCs | Native Hardware Capabilities | Dynamic Feature Query & Fallback Boundary |
| --- | --- | --- | --- |
| **Fixed-Function 2D Blitter** | **STM32 Chrom-ART DMA2D**, **NXP PXP**, **Renesas DRW2D**, **ESP32-P4 PPA** | Axis-aligned rectangle fills (`fill_rect`), pixel-format conversion (`RGB565` ↔ `ARGB8888`), and unrotated / scale-only texture blits (`blit`) | No vector path rasterizer or 3D perspective—route `fill_rect` and `blit` to hardware, and delegate rounded corners, Bézier paths, and text to `SwRenderer` |
| **2.5D Vector & Blit GPU** | **VeriSilicon VG-Lite** (NXP i.MX RT1170 / RT595, BES2700 / BES2800, Actions) | Hardware cubic/quadratic Bézier path tessellation (`vg_lite_draw` with `NonZero` / `EvenOdd`), 3×3 perspective matrix blits (`vg_lite_blit`), linear/radial gradients (`gcFEATURE_BIT_VG_LINEAR_GRADIENT_EXT`), and path scissor/masking (`gcFEATURE_BIT_VG_MASK`) | Query Silicon IP revision capabilities at runtime via **`vg_lite_query_feature(feature)`** inside `RenderEngine::route`: dispatch supported `fill_path`, `stroke_path`, projective `blit`, and gradients to `vg_lite_*`, and fall back to `SwRenderer` only when a specific chip revision lacks a feature (e.g. `ApplyBlur` or unimplemented radial gradient extensions) |

With `RenderEngine<T>` and `compose_backend!`, you only write the fast path for the commands your peripheral supports. For every draw call:
1. Your engine's `route(&self, target, request)` inspects the `DrawRequest` (and, on configurable IP like **VG-Lite**, checks cached `vg_lite_query_feature(gcFEATURE_BIT_VG_*)` flags);
2. If the hardware supports the exact geometry, paint, and blend mode, `route` returns `Ok(RenderRoute::Native)` and `submit` drives the peripheral (`DMA2D` registers or `vg_lite_draw` / `vg_lite_blit`);
3. For everything else, `route` delegates to `target.route(request)` or returns `ExactFallback`, and `compose_backend!` automatically runs `end(&mut self, target)` (e.g. polling `DMA2D TCIF` or calling `vg_lite_finish()`) before `SwRenderer` touches the shared framebuffer.

<ArchFlow kind="compose-backend-route" />

### Example A: Fixed-function 2D blitter (`DMA2D` / `PXP`) {#example-a-fixed-function-2d-blitter}

Full-frame factories implement `FullFrameFactory<B>` (`type Renderer<'a>` and `make`) alongside `RendererFactory<B>`, delegating `present_frame` and `snapshot_frame` to `present_full_frame` and `snapshot_full_frame` (and inheriting the default no-op `visit_caches` hook when they hold no internal caches):

```rust
use mirui::render::{
    ActiveFlush, DrawCommand, DrawRequest, FramePaintContext, FullFrameFactory, PreparedDraw,
    PresentError, PresentTimings, RenderEngine, RenderError, RenderRoute, Renderer,
    RendererFactory, SwRenderer, SwRendererFactory, present_full_frame, snapshot_full_frame,
};
use mirui::surface::FramebufferAccess;
use mirui::types::{Fixed, PhysicalRect, Viewport};
use mirui_macros::compose_backend;

#[derive(Default)]
pub struct Dma2dEngine {
    pub hw_fills: u32,
}

impl<'a> RenderEngine<SwRenderer<'a>> for Dma2dEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        // DMA2D only accelerates unrotated, non-projective, sharp-cornered opaque rectangle fills:
        if request.projective.is_identity()
            && request.command.transform().is_identity()
            && let DrawCommand::Fill {
                quad: None,
                radius,
                opa: 255,
                ..
            } = request.command
            && *radius == Fixed::ZERO
        {
            return Ok(RenderRoute::Native);
        }
        // Delegate rounded rects, paths, text, and blits to SwRenderer:
        target.route(request)
    }

    fn begin(&mut self, _target: &mut SwRenderer<'a>) -> Result<(), RenderError> {
        // Clean & invalidate D-Cache before DMA2D writes into shared SRAM/PSRAM.
        Ok(())
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        let request = draw.request();
        if self.route(target, &request)? == RenderRoute::Native
            && let DrawCommand::Fill { area, color, .. } = request.command
        {
            self.hw_fills += 1;
            // In production, program DMA2D OMAR / OOR / NLR with `target.viewport.physical_rect(...)`.
            let _ = (area, color);
        }
        target.submit(draw)
    }

    fn end(&mut self, _target: &mut SwRenderer<'a>) {
        // Poll DMA2D TCIF (Transfer Complete Interrupt Flag) before CPU software rasterization resumes.
    }
}

compose_backend! {
    pub struct Dma2dHybrid {
        sw: SwRenderer,
        dma2d: Dma2dEngine,
    }
    route {
        default => sw,
        fill_rect => dma2d,
    }
}

#[derive(Default)]
pub struct Dma2dFactory {
    sw: SwRendererFactory,
}

impl<B: FramebufferAccess> FullFrameFactory<B> for Dma2dFactory {
    type Renderer<'a>
        = Dma2dHybrid<SwRenderer<'a>, Dma2dEngine>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a> {
        let sw = self.sw.make(backend, transform);
        Dma2dHybrid::new(sw, Dma2dEngine::default())
    }
}

impl<B: FramebufferAccess> RendererFactory<B> for Dma2dFactory {
    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn mirror_buffers(
        &mut self,
        backend: &mut B,
        plan: &mirui::ui::dirty::DirtyRegions,
        redraw: &[PhysicalRect],
        transform: &Viewport,
    ) -> Result<(), RenderError> {
        self.sw.mirror_buffers(backend, plan, redraw, transform)
    }

    fn trim_memory(&mut self) {
        RendererFactory::<B>::trim_memory(&mut self.sw);
    }
}
```

### Example B: VeriSilicon VG-Lite vector GPU with `vg_lite_query_feature` {#example-b-vg-lite-vector-gpu}

Unlike a simple DMA blitter, **VG-Lite** natively accelerates vector paths (`M / L / Q / C / Z` commands via `vg_lite_path_t` and `vg_lite_draw`), rounded rectangles, strokes (`gcFEATURE_BIT_VG_STROKE_PATH`), 3×3 perspective matrix blits (`vg_lite_blit`), and hardware gradients. Because different SoC vendors synthesize VG-Lite with different `gcFEATURE_BIT_VG_*` straps, query the hardware feature bits at initialization (or via `vg_lite_query_feature`) and route `fill_path`, `stroke_path`, `fill_rect`, and `blit` accordingly:

```rust
use mirui::render::{
    DrawCommand, DrawRequest, Paint, PreparedDraw, RenderEngine, RenderError, RenderRoute,
    Renderer, SwRenderer,
};
use mirui_macros::compose_backend;

/// Cached result of `vg_lite_query_feature(gcFEATURE_BIT_VG_*)` probed at boot.
#[derive(Clone, Copy)]
pub struct VgLiteFeatures {
    pub stroke_path: bool,     // gcFEATURE_BIT_VG_STROKE_PATH
    pub linear_grad_ext: bool, // gcFEATURE_BIT_VG_LINEAR_GRADIENT_EXT
    pub radial_grad: bool,     // gcFEATURE_BIT_VG_RADIAL_GRADIENT
}

pub struct VgLiteEngine {
    pub features: VgLiteFeatures,
    pub hw_paths: u32,
}

impl<'a> RenderEngine<SwRenderer<'a>> for VgLiteEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        match request.command {
            // VG-Lite natively tessellates cubic/quadratic Bézier paths & rounded rects:
            DrawCommand::FillPath { paint, .. } => {
                let paint_ok = match paint {
                    Paint::Color(_) => true,
                    Paint::LinearGradient(_) => self.features.linear_grad_ext,
                    Paint::RadialGradient(_) => self.features.radial_grad,
                };
                if paint_ok {
                    Ok(RenderRoute::Native)
                } else {
                    target.route(request)
                }
            }
            DrawCommand::StrokePath { paint, .. } if self.features.stroke_path => match paint {
                Paint::Color(_) => Ok(RenderRoute::Native),
                _ => target.route(request),
            },
            // VG-Lite supports 3x3 homography matrices in vg_lite_blit / vg_lite_draw:
            DrawCommand::Fill { .. } | DrawCommand::Blit { .. } => Ok(RenderRoute::Native),
            // Gaussian blur or unsupported features fall back cleanly to SwRenderer:
            _ => target.route(request),
        }
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        let request = draw.request();
        if self.route(target, &request)? == RenderRoute::Native {
            self.hw_paths += 1;
            // Encode mirui::render::PathCmd into VLC_OP_MOVE / LINE / QUAD / CUBIC / CLOSE
            // and submit via `vg_lite_draw(&vg_target, &vg_path, fill_rule, &matrix, blend, color)`.
        }
        target.submit(draw)
    }

    fn end(&mut self, _target: &mut SwRenderer<'a>) {
        // Call `vg_lite_finish()` so the command buffer completes before CPU accesses the buffer.
    }
}

compose_backend! {
    pub struct VgLiteHybrid {
        sw: SwRenderer,
        vglite: VgLiteEngine,
    }
    route {
        default => sw,
        fill_rect => vglite,
        fill_path => vglite,
        stroke_path => vglite,
        blit => vglite,
    }
}
```

Pass the custom factory to `App::builder(surface).renderer(Dma2dFactory::default()).build()`. For full GPU backends that own device textures rather than a CPU framebuffer, implement `Renderer` + `BackendTarget` directly; see [Backend target storage](backend-targets.md) and [Exact backend fallback](backend-fallback.md).

---

## Bare-metal clocks, flash storage, and audio {#clocks-storage-and-audio}

### 1. Monotonic clock (`mirui::core::time::set_clock`) {#_1-monotonic-clock-mirui-core-time-set-clock}

On `std`, `mirui` automatically anchors a monotonic clock on first read. On `no_std`, wire a nanosecond clock function directly during app construction with `App::builder(surface).clock(board_uptime_ns).build()`—which calls `mirui::core::time::set_clock` and installs `MonoClock` in one step—or package it as a reusable `Plugin`:

```rust
use mirui::app::plugin::{Plugin, PluginContext};
use mirui::core::time;
use mirui::ecs::MonoClock;

fn board_uptime_ns() -> u64 {
    // Read hardware timer / DWT cycle counter / RTOS tick converted to nanoseconds:
    16_666_667
}

pub struct BoardClockPlugin;

impl Plugin for BoardClockPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        time::set_clock(board_uptime_ns);
        app.add_resource(MonoClock::from_time_source());
    }
}
```

Install the plugin with `app.add_plugin(BoardClockPlugin)` (or prefer the one-liner `App::builder(surface).clock(board_uptime_ns).build()`).

### 2. Tick-less sleep and low-power main loop (`wfi` & RTOS pacing) {#_2-tick-less-sleep-and-low-power-main-loop}

On battery-powered wearables and sensor nodes, spinning `app.tick()` in a busy loop wastes power. `app.try_step()` runs input, systems, and the dirty-region render in one call and returns `Result<StepOutcome, RenderError>` (`StepOutcome::Presented`, `StepOutcome::Idle`, or `StepOutcome::Quit`) without needing a manual flush flag. Pace the next frame after `Presented`; on `Idle`, block on an RTOS semaphore or execute `wfi` (Wait For Interrupt). Keep a periodic wake-up timer armed alongside touch and rotary interrupts so long-press detection and `#[timer]` schedules still advance:

```rust
use mirui::app::StepOutcome;
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;

let surface = FramebufSurface::new(240, 240, |_buf, _area| {
    // Flush dirty pixels to the display bus (SPI/DMA).
});
let mut app = App::new(surface);
let _root = app.spawn_root().id();
app.render().unwrap();

// Single iteration of a low-power embedded event loop:
match app.try_step() {
    Ok(StepOutcome::Presented) => {
        // Active frame: pace to 60 Hz (16 ms) or wait for VSync / DMA completion.
    }
    Ok(StepOutcome::Idle) => {
        // Idle frame: nothing was flushed. Enter WFI or wait on an IRQ semaphore.
    }
    Ok(StepOutcome::Quit) => { /* exit loop */ }
    Err(_err) => { /* log or recover from RenderError */ }
}
```

### 3. Flash / KV storage (`mirui::core::storage::Storage`) {#_2-flash-kv-storage-mirui-core-storage-storage}

To persist `#[model(persistence)]` state to SPI NorFlash, LittleFS, NVS, or EEPROM, implement the synchronous `Storage` trait and pass it to `PersistencePlugin::new(storage)`. Return `WriteOutcome::Unchanged` when the stored bytes already match `value` to avoid redundant flash erase/program cycles:

```rust
use alloc::vec::Vec;
use mirui::core::storage::{Storage, StorageError, WriteOutcome};

pub struct FlashKvStorage;

impl Storage for FlashKvStorage {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let _ = key;
        // Return Ok(None) only when the key does not exist; return Err(StorageError::Io) on CRC/bus errors.
        Ok(None)
    }

    fn write(&mut self, key: &str, value: &[u8]) -> Result<WriteOutcome, StorageError> {
        if self.read(key)?.as_deref() == Some(value) {
            return Ok(WriteOutcome::Unchanged);
        }
        // Write `value` to flash/KV sector for `key`:
        Ok(WriteOutcome::Written)
    }

    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        let _ = key;
        Ok(())
    }
}
```

### 4. I2S / DMA audio synthesis (`AudioMixer` & `AudioSink`) {#_3-i2s-dma-audio-synthesis-audiomixer-audiosink}

When the `audio` feature is enabled, `AudioMixer<V>` synthesizes polyphonic waveforms and scores into caller-owned `i16` PCM slices with zero heap allocation. Drive `mixer.render_mono(&mut dma_half_buffer)` from an I2S DMA interrupt or RTOS audio task, and implement `AudioSink` to forward `AudioCommand`s from `app.audio()`:

```rust
use mirui::audio::{AudioBank, AudioCommand, AudioMixer, AudioSink, MixerError};

static BANK: AudioBank = AudioBank::new(&[]);

pub struct I2sAudioSink {
    mixer: AudioMixer<8>,
}

impl I2sAudioSink {
    pub fn new(sample_rate: u32) -> Result<Self, MixerError> {
        Ok(Self {
            mixer: AudioMixer::new(&BANK, sample_rate)?,
        })
    }

    /// Call from I2S DMA half-transfer / transfer-complete ISR or audio thread:
    pub fn fill_dma_buffer(&mut self, pcm_mono: &mut [i16]) {
        self.mixer.render_mono(pcm_mono);
    }
}

impl AudioSink for I2sAudioSink {
    type Error = MixerError;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        Ok(())
    }

    fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
        self.mixer.apply(command)
    }
}
```

---

## Porting verification checklist {#porting-checklist}

| Step | Verification Target | Symptom if Misconfigured | Fix |
| --- | --- | --- | --- |
| **01 · Headless Smoke Test** | Mount `#[compose]` tree on `App::headless(W, H)` in `cargo test` | Panic or truncated text on device | Increase `Text(capacity: N)` or `PathStore` capacity before flashing hardware |
| **02 · Colorbar & Endianness** | Draw red, green, and blue `View` bars (`(255,0,0)`, `(0,255,0)`, `(0,0,255)`) | Red and blue swapped, or green bar has striped noise | Swap `RGB565` ↔ `RGB565Swapped` (byte order) or toggle panel `MADCTL` BGR bit |
| **03 · Sub-Window Stride** | Tap a small button so `flush(area)` receives `area.width() < W` | Partial update appears diagonal or sheared | Ensure `CASET/RASET` end coords are inclusive `(x+w-1, y+h-1)` and row offset advances by `W * bpp` |
| **04 · D-Cache & DMA Sync** | Animate a fast-moving slider or scroll list | Horizontal stale-pixel tearing bands inside dirty rect | Call `SCB_CleanDCache_by_Addr` before DMA and wait for DMA completion in `begin_flush()` |
| **05 · Touch & Idle Sleep** | Tap buttons in all 4 corners, then leave screen idle | Corner taps inverted; high idle current draw | Apply the `MADCTL` touch transform table and enter `wfi` after a `tick()` that flushes nothing |

---

## Hardware reference projects (`mirui-examples`) {#hardware-reference-projects}

Complete board bring-up implementations live in [`W-Mai/mirui-examples`](https://github.com/W-Mai/mirui-examples) and exercise the same `Surface`, dirty-region flush, input, and `no_std` contracts documented above:

| Project | Target Hardware / Emulator | Demonstrated Integration |
| --- | --- | --- |
| **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)** | ESP32-C3 Super Mini + ST7735S `128×128` SPI TFT (`SCK=GPIO5`, `SDA=GPIO4`, `CS=GPIO6`, `DC=GPIO7`, `RST=GPIO3`, `LED=GPIO2`) | Full gallery demos, `RGB565Swapped` partial SPI flushes (up to 160 FPS dirty refresh at 26 MHz SPI), and an Espressif QEMU UART offscreen diagnostic (`esp-test-offscreen`). |
| **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)** | ESP32-C3 Super Mini + ST7735S + BLE radio (`esp-radio` + `trouble-host`) | Async Embassy runtime combining BLE GATT song uploads from a browser controller with real-time beat-aligned chord prompting on a `128×128` TFT. |
| **[`nuttx_demo`](https://github.com/W-Mai/mirui-examples/tree/main/examples/nuttx_demo)** | Apache NuttX `rv-virt:fb` (QEMU `virtio-gpu`) | POSIX `/dev/fb0` framebuffer (`RGB565` / `RGBA8888`), touch + keyboard event polling, and partial refresh via the `nuttx` backend feature. |

### Placing hot paths in instruction RAM {#hot-code-iram}

On XIP MCUs with small instruction caches, moving hot `mirui` modules from Flash into executable RAM (`.rwtext` on `esp-hal`, `.itcm` / `.ramfunc` on Cortex-M, etc.) can eliminate Flash cache-miss stalls. Because executable section names and RAM budgets vary by chip and board, `mirui` stays chip-agnostic and leaves code placement to the firmware's own linker script.

With `esp-hal`, enable its `.rwtext` linker hook (`ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"` in `.cargo/config.toml`) and provide a board-local `rwtext_hook.x` on the linker search path (via `build.rs` `cargo:rustc-link-search`). Include both `.literal.*` and `.text.*` so Xtensa PC-relative literal pools stay next to their functions:

```ld
/* rwtext_hook.x — adjust the module list to fit your chip's IRAM budget */
*(.literal.*mirui*ecs*world* .text.*mirui*ecs*world*)
*(.literal.*mirui*app*frame* .text.*mirui*app*frame*)
*(.literal.*mirui*app*runner* .text.*mirui*app*runner*)
*(.literal.*mirui*ui*render_system* .text.*mirui*ui*render_system*)
*(.literal.*mirui*render*backends*sw*rect_fill* .text.*mirui*render*backends*sw*rect_fill*)
```

Because `rwtext_hook.x` is included inside `.rwtext` before `_rwtext_len`, `esp-hal` accounts for the extra IRAM usage automatically. Always check the linked `.rwtext` / stack reservation and measure peak stack use under load—especially on MCUs where instruction RAM shares SRAM with heap and stack. For Cortex-M or other HALs, place the selected `.text.*` input sections in that target's executable RAM section (such as `.itcm` or `.ramfunc`).

For general optimization guides (UI/layout, build/memory/bus) and chip-specific recipes (ESP32-S3/C3, ARM Cortex-M, and Linux/NuttX), see [Performance Tuning](tuning/index.md).
