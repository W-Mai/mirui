# Performance Tuning {#performance-tuning}

On embedded and constrained hardware, **2× or more of the frame-rate difference** for identical UI code often comes from application structure and firmware-side configuration—layout invalidation scope, pixel format alignment, external memory clocks, cache line sizes, hot-path instruction RAM placement, and display flush strategies.

This section sits after [Porting a display and input backend](../porting.md) (getting pixels on screen) and [Timing diagnostics](../timing-diagnostics.md) (measuring where time goes), split cleanly into **general domain-based optimization guides** and **chip- and board-specific recipes**.

---

## Guide Map {#tuning-map}

### General Optimization (By Domain, Chip-Agnostic) {#general-guides}

| Guide | When to Read | Topics Covered |
| --- | --- | --- |
| **[UI, Layout & Rendering](ui-and-rendering.md)** | High `layout` / `render` CPU time, heap fragmentation, wasted redraws | Paint-only properties (`PaintOnly`), analytic commands (`Arc` / `Fill`) vs per-frame `Path`, bounded caches & zero-heap `MIRX` assets, source pixel-format alignment, `RedrawStrategy` |
| **[Build, Memory & Bus](build-and-memory.md)** | Flash XIP stalls, external memory bandwidth walls, binary bloat, flush blocking | `opt-level = "s"` vs `3`, `.affine()` & log stripping, placing hot paths in executable RAM (generic linker rules), cache & write-allocate bandwidth walls, DMA/dual-core flush offload, SIMD boundaries |

### Chip & Device Guides (By Hardware Family & Board) {#device-guides}

| Chip Family / Platform | Covered Chips & Reference Setups | Key Topics | Page |
| --- | --- | --- | --- |
| **ESP32 Family** | [`ESP32-S31`](esp32/esp32-s31.md) (320 MHz RV32IMAFC + 250 MHz Octal PSRAM + PPA), [`ESP32-S3`](esp32/esp32-s3.md) (PSRAM display boards), [`ESP32-C3`](esp32/esp32-c3.md) (RV32IMC SRAM-only panels) | Octal PSRAM / `code_in_psram`, hardware 2D PPA + `DMA_AXI` Age-1 scroll blit, 64 KiB D-Cache, `rwtext_hook.x`, dual-core QSPI flush & PIE boundaries | [ESP32 Family Overview](esp32/index.md) |
| **ARM Cortex-M Family** | `STM32H7 / F7 / U5`, `NXP i.MX RT1060 / 1170`, `STM32F4 / G4`, `RP2040 / RP2350`, `nRF52840` | ITCM/DTCM placement, `DMA2D`/`PXP` routing, dirty-rect D-Cache maintenance, `.ramfunc` templates | [ARM Cortex-M Family](cortex-m.md) |
| **Embedded Linux & RTOS** | Linux `DRM/KMS`, Linux `fbdev`, Apache NuttX `/dev/fb0` | Zero-swap pixel formats, shadow buffers, page-flip mirroring, and `max_fps` pacing | [Embedded Linux & RTOS](linux-rtos.md) |

---

## Standard Cross-Platform Benchmarks & Silicon Scorecard {#benchmark-overview}

`mirui-bench` (`#![no_std] + alloc`) provides 24 deterministic workloads spanning **Core & ECS runtime, 2D/vector/text/scroll rasterization primitives, memory-wall microbenchmarks, composite UI scenes, and same-source Native vs `mirvm` parity**. Each tier reports a tier-scoped geometric-mean **`mirui Score v1`** (`Core & ECS 15%`, `Graphics 35%`, `Text & Layout 20%`, `Real-World UI 30%`—incorporating frame-to-frame MAD jitter and P99 tail-latency weighting) alongside a standalone `0–100` Stability Index. Use the top-right toggle to compare **Standard** quality against the [**Embedded Crisp**](ui-and-rendering.md#embedded-crisp) preset (1:1 multi-strike `A4` fonts + `SwQuality::CRISP`), and switch the matrix to **CPU / Mem** to inspect target-FPS CPU load (`@30 / @60 FPS`), on-chip `IRAM`/`SRAM` & external `PSRAM` peaks, and steady-state allocations per frame; every visual workload is FNV-64 bit-exact verified against its host reference framebuffer. Manage golden snapshots, hardware profile imports, and bit-exact verification via `cargo xtask bench <gen-assets|export-assets|import|patch-footprint|verify|quality-ab>`.

<TuningBenchmark overview />

---

## Measure First: Diagnosing by Frame Phase {#measure-first}

Before modifying linker scripts or memory clocks, break each frame into its six phases using `FpsSummaryPlugin` or `FrameTimings` from [Timing diagnostics](../timing-diagnostics.md), then jump to the matching guide:

| Dominant Phase | Typical Symptom | Where to Start |
| --- | --- | --- |
| **`input` high** | Touch drag or tap page switch takes >15% of frame time | Check whether handlers format strings heavily or trigger redundant layout; on XIP MCUs check whether input/binding code is thrashing Flash I-Cache → [Build, Memory & Bus](build-and-memory.md#executable-ram) |
| **`layout` high** | High-frequency counters or animations spike layout time | Avoid binding animated values directly to `width` / `height`; use paint-only `#[component]` properties and fixed-width numeric labels → [UI, Layout & Rendering](ui-and-rendering.md#paint-only-hot-props) |
| **`render` high (fills / blits slow)** | Time scales linearly with damaged pixel count | Check **pixel format** (eliminate byte swaps), **external memory clock & D-Cache**, and whether a 2D blitter can take over via `compose_backend!` → [Build, Memory & Bus](build-and-memory.md#memory-bandwidth-and-cache) |
| **`render` high (rings / paths / text slow)** | Small dirty area yet heavy CPU time | Replace per-frame `Path::new()` + `FillPath` with zero-heap analytic `DrawCommand::Arc` / `Fill`; move rasterizer and glyph decode hot paths into IRAM / ITCM → [UI, Layout & Rendering](ui-and-rendering.md#prefer-analytic-draw-commands) |
| **`flush` high** | Rendering is fast yet total FPS stalls | Check SPI/QSPI clock and whether DMA blocks the UI loop; compare `RedrawStrategy::Adaptive` vs `BoundingBox`; offload flushes to a second core when available → [Build, Memory & Bus](build-and-memory.md#dma-and-multicore-flush) |
| **`seed` high** | Small leaf update scans coverage across a large tree | Check whether an ancestor transform or offscreen clip disables the `PaintOnly` fast coverage update path → [UI, Layout & Rendering](ui-and-rendering.md#dirty-and-redraw-strategy) |

---

## Where to Add a New MCU or Board {#adding-new-devices}

To keep these guides easy to navigate as hardware coverage grows, place new entries according to their scope:

1. **New general optimization technique (chip-agnostic)**
   - UI authoring, layout, draw commands, assets, or dirty regions → add to [UI, Layout & Rendering](ui-and-rendering.md);
   - Build profiles, linker sections, caches, bus bandwidth, DMA, or SIMD → add to [Build, Memory & Bus](build-and-memory.md).
2. **New SoC within an existing chip family** (for example `ESP32-S2`, `ESP32-C6`, `ESP32-P4`, or splitting `ARM Cortex-M` into `STM32H7` / `RP2350`)
   - Add a paired level-3 page `<chip>.md` under that family's folder (for example `docs/{zh,en}/tuning/esp32/esp32-p4.md`), and register it in the family overview (`esp32/index.md`) and `docs/.vitepress/lib/handbook.mjs`;
   - For a specific commercial dev board using an already-documented SoC (such as a Waveshare or M5Stack display kit), append a `### <Board Model>` subsection inside that chip's level-3 page.
3. **Entirely new chip family** (for example `WCH CH32`, `Bouffalo Lab`, or `Allwinner`)
   - Start with a paired level-2 page `docs/{zh,en}/tuning/<family>.md`; once multiple SoCs accumulate, promote it to `<family>/index.md` (level-2 overview) plus `<family>/<chip>.md` (level-3 SoC pages), and update this table, `docs/.vitepress/lib/handbook.mjs`, and `docs/.vitepress/lib/page-index.mjs`.
4. **Full flashable board bring-up firmware**
   - Keep complete board projects in [`W-Mai/mirui-examples`](https://github.com/W-Mai/mirui-examples) (or community board templates); keep reusable tuning recipes, linker fragments, and benchmark tables here, linked to those examples.

> [!TIP]
> When contributing hardware measurements, include CPU clock, Flash/RAM mode, resolution, pixel format, and build profile so results are reproducible.
