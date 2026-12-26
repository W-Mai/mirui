# ARM Cortex-M Family {#cortex-m-family}

This page collects firmware-side tuning templates for ARM Cortex-M devices—both high-performance M7/M33 chips with TCM and 2D blitters and compact SRAM-only M4/M0+ MCUs. See [UI, Layout & Rendering](ui-and-rendering.md) and [Build, Memory & Bus](build-and-memory.md) for chip-agnostic guidance.

---

## High-Performance Cortex-M7 / M33 (STM32H7 / F7 / U5 · NXP i.MX RT1060 / 1170) {#high-perf-cortex-m}

**Hardware profile**: 400–600 MHz cores, dedicated zero-wait ITCM / DTCM, 32-byte I/D-Cache lines, on-chip 2D blitters (STM32 `DMA2D` / NXP `PXP`) or 2.5D vector GPUs (`VG-Lite`), typically driving LTDC / MIPI DSI / parallel RGB panels from double-buffered SDRAM.

### 1. Place Hot Code in ITCM, Stack/Scratch in DTCM, and Framebuffers in AXI/SDRAM {#cortex-m-tcm-placement}

- **ITCM**: place `mirui`'s software fallback rasterizers, font rasterization, text layout, and Flex layout;
- **DTCM**: place the main stack, active ECS state, and `SwRenderer` scratch buffers;
- **AXI SRAM / External SDRAM**: place double-buffered framebuffers and DMA source textures (on Cortex-M7, peripheral DMA controllers generally **cannot access core-private DTCM** directly).

Generic GNU `ld` fragment (copied from Flash LMA to ITCM VMA during startup before `main`):

```txt
.itcm_text : ALIGN(4)
{
  _sitcm = .;
  *(.text.*5mirui6render7texture6pixels*)
  *(.text.*5mirui6render8backends2sw5label*)
  *(.text.*5mirui6render8backends2sw9rect_fill*)
  *(.text.*5mirui6render6raster*aet*)
  *(.text.*5mirui6render4font4mirx*6raster*)
  *(.text.*5mirui4text6layout*try_layout*)
  *(.text.*8textflow6layout*)
  *(.text.*5mirui2ui6layout4flex*compute_node*)
  *(.text.*5mirui2ui13render_system5paint*)
  . = ALIGN(4);
  _eitcm = .;
} > ITCM AT > FLASH
_siitcm = LOADADDR(.itcm_text);
```

### 2. Offload `Fill` and `Blit` to `DMA2D` / `PXP` via `compose_backend!` {#cortex-m-2d-blitter}

Following [Porting · Tier 3](../porting.md#tier-3-hardware-acceleration):
- Route the largest-area operations first—opaque or constant-alpha axis-aligned **`Fill` (`radius == 0`)** and **1:1 `Blit`**—to `DMA2D` / `PXP`;
- Let rounded corners, antialiased paths, scaled blits, and glyph runs fall back automatically to `SwRenderer` executing out of ITCM;
- Drain in-flight 2D blitter transfers in `RenderEngine::end` (or before any CPU fallback touches the same target) so hardware and software writes never race.

### 3. Scope D-Cache Maintenance to the Dirty Rectangle {#cortex-m-dcache}

Avoid global `SCB_CleanDCache()` calls that flush hot layout trees out of cache:
- **After CPU draw → before DMA / LTDC read**: align dirty-rectangle row bounds to 32-byte cache-line boundaries and call `SCB_CleanDCache_by_Addr`;
- **After DMA2D write → before CPU draws antialiased glyphs on top**: call `SCB_InvalidateDCache_by_Addr` on that region so the CPU does not read stale cache lines;
- **MPU alternative**: map the SDRAM framebuffer region as **Write-Through** (avoids post-CPU cleans for continuous LTDC scanout, requiring only invalidation after DMA writes) or **Normal Non-Cacheable**.

### 4. Parallel RGB / LTDC Format and Double-Buffer Mirroring {#cortex-m-ltdc}

- Use native little-endian `ColorFormat::RGB565` (16-bpp) or `BGRA8888` / `RGBA8888` matching the display controller rather than SPI-only `RGB565Swapped`;
- For zero-copy alternating DMA/LTDC scanout without inter-buffer copies, pair `FramebufSurface::ping_pong` with a `PixelTransport` (defaults to `BackbufferPersistence::DoubleBuffered` Age-2 dirty-union repainting; align buffers `#[repr(align(32))]` and clean `TransferFrame::regions` or `contiguous_row_band()` inside `PixelTransport::start`). Otherwise, implement `FramebufferAccess::all_buffers` (see [Double-buffered scanout and automatic mirroring](../porting.md#double-buffered-scanout-and-mirroring)) so `SwRendererFactory` mirrors only damaged regions instead of full screens.

---

## Compact Cortex-M (STM32F4 / G4 · RP2040 / RP2350 · nRF52840) {#compact-cortex-m}

**Hardware profile**: 128–520 KiB on-chip SRAM, no external PSRAM, typically driving `128×128` to `240×320` SPI displays.

### Key Tuning Checklist {#compact-cortex-m-checklist}

1. **Build, DCE, and memory budgets**: `opt-level = "s"` + `lto = "fat"` + `log-max-level-off` + `AppConfig::mcu_standard()` (pure `no_std` already defaults to 2D `affine()`). On tight Flash/SRAM parts, pair `SwRasterizer::BASIC` (opting back in only needed ops via `.with_*()`), `StaticBitmapFont` via `AppBuilder::fonts(...)` (`ResolveFonts` typestate DCE drops the embedded MIRX font), and `TextEngine::SIMPLE` (see [Micro-MCU DCE](build-and-memory.md#micro-mcu-dce)), keeping fonts and icons in Flash `.rodata` via `include_mirx!` / `path!`.
2. **Band rendering or static framebuffer + SPI DMA**: when a full framebuffer does not fit in SRAM (e.g. `240×320` RGB565 = `150 KiB` on a 128–256 KiB MCU), use [`BandSurface::single` or `BandSurface::ping_pong`](../porting.md#band-surface-and-pixel-transport) with a 16–40 line strip buffer (`7.5–18.8 KiB`) and zero-copy SPI DMA. When a full framebuffer fits, place it in static `#[repr(C, align(32))]` BSS via `FramebufSurface::from_buffer` with `ColorFormat::RGB565Swapped`. On `RP2040` (16 KiB XIP QSPI cache), put the innermost pixel loops into `.ramfunc`:

```txt
.ramfunc : ALIGN(4)
{
  _sramfunc = .;
  *(.text.*5mirui6render7texture6pixels*)
  *(.text.*5mirui6render8backends2sw5label*draw_binary*)
  *(.text.*5mirui6render8backends2sw9rect_fill*)
  . = ALIGN(4);
  _eramfunc = .;
} > RAM AT > FLASH
```

3. **Dual-core RP2040 / RP2350**: run `mirui` rendering and input on Core 0 and PIO/SPI DMA flushes plus sensor polling on Core 1.
