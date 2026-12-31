# Build, Memory & Bus Optimization {#build-and-memory}

Once your UI code avoids redundant layout solves and per-frame allocations, remaining frame time lives in **compiler optimization flags, instruction/data cache hit rates, external memory bus bandwidth, and display flush synchronization**. This page covers the chip-agnostic systems playbook; for chip-specific HAL switches, linker hooks, and on-device notes, see the [ESP32](esp32/index.md), [ARM Cortex-M](cortex-m.md), and [Embedded Linux & RTOS](linux-rtos.md) pages.

---

## 1. Release Profiles and Feature Trimming {#build-profile-and-features}

### Why XIP MCUs Should Default to `opt-level = "s"` Instead of `3` {#opt-level-tradeoff}

On XIP MCUs with 8–32 KiB instruction caches, code bloat directly reduces I-Cache hit rates and increases Flash/PSRAM bus contention. Aggressive inlining and unrolling under `opt-level = 3` commonly expands `.text` by 50%–70% and can make text and interactive frames slower on real hardware (see the [ESP32-S3 `-Os` vs `-O3` notes](esp32/esp32-s3.md#esp32-s3-dual-core-pie)).

Recommended embedded release baseline:

```toml
[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = "debuginfo"
```

Reserve `opt-level = 3` for:
1. Application processors with large L1/L2 caches and DRAM-resident code (such as ARM Cortex-A Linux);
2. Individual compute-heavy leaf crates via `[profile.release.package.<crate>] opt-level = 3`, validated with on-device A/B numbers.

### Trim 3D Projection and Unused Logs {#feature-trimming}

- **2D `affine()` vs 3D `projective()` boundary**: pure `no_std` builds already default to 2D affine software rasterization (`SwRasterizer::AFFINE`), dead-code-eliminating the 3D projection table (~27 KiB Flash on RV32IMC) unless `.projective()` is called explicitly. When `std` is enabled (including via Cargo workspace feature unification), the default switches to `projective()`, so call `.affine()` on `App::builder(surface)` to disable 3D perspective and drop that code;
- Strip unused log levels at compile time (`features = ["log-max-level-off"]` or `log-max-level-error`) so format strings and `core::fmt` machinery are dead-code eliminated (see [Logging & feature flags](../logging-features.md));
- For targets without hardware atomics (such as `riscv32imc-unknown-none-elf`), keep a cross-compile check in local verification or CI:

```bash
cargo build --lib --no-default-features --features quad-aa --target riscv32imc-unknown-none-elf
```

### Micro-MCU DCE & Compact Memory Layout {#micro-mcu-dce}

For tight Flash and SRAM envelopes (128–400 KiB SRAM, 256 KiB–1 MiB Flash), four built-in seams eliminate unused subsystems at link time without feature explosion:

- **7-op `SwRasterizer` capability DCE**: `SwRasterizer` splits seven optional software operations—`projection`, `path`, `arc`, `gradient`, `transformed`, `blur`, and `sdf_font`—into static dispatch tables. Start from `SwRasterizer::BASIC` (solid and rounded rects, borders, pixel-aligned lines, axis-aligned blits, and bitmap coverage glyphs across all 5 pixel formats) and opt back in individually with `.with_path()`, `.with_arc()`, `.with_gradient()`, `.with_transformed()`, `.with_blur()`, `.with_sdf_font()`, or `.with_projective()` (or trim `AFFINE`/`PROJECTIVE` with `.without_*()`), then pass it to `App::builder(surface).rasterizer(...)`. Unselected tables fail closed with `RenderError::Unsupported` and are eliminated by LTO even across `dyn Renderer`.
- **`StaticBitmapFont` + `ResolveFonts` typestate DCE**: wrap a Flash-resident `&'static StaticBitmapFont` (`A1` or `A4`, `O(1)` printable ASCII lookup + optional sorted `StaticSparseGlyph` binary search, `memory_bytes() == 0`) with `Font::from_static_bitmap(&FONT)` and supply it via `App::builder(surface).fonts(FontManager::new(MaxSize::Bytes(0), font))`. Because `AppBuilder` resolves fonts through the `ResolveFonts` typestate (`UseDefaultFonts` vs `ExplicitFonts`), passing explicit fonts prevents the embedded default MIRX font and MIRX font decoder from being linked.
- **`TextEngine::SIMPLE`**: pass `.text_engine(TextEngine::SIMPLE)` on `AppBuilder` or `AppConfig` for single-scalar left-to-right text with zero Unicode lookup tables and zero shaping workspace storage; LTO strips the full Unicode, bidi, grapheme, and shaping tables (unsupported scripts/features fail closed with `TextLayoutError::UnsupportedCapability`).
- **Flat `SnapshotTree` & 64-byte `SnapshotNode`**: retained layout stores active nodes contiguously in BFS level order inside `SnapshotTree` with a compile-time-verified **64-byte `SnapshotNode`**, validating `Style` in `World` via a deterministic 64-bit `style_hash` rather than duplicating `LayoutStyle` per node—keeping SRAM footprint small and L1/D-Cache locality tight during layout and damage passes.

```rust,ignore
use mirui::app::{App, AppConfig};
use mirui::core::cache::MaxSize;
use mirui::render::font::{Font, FontManager, StaticBitmapFont};
use mirui::render::{SwQuality, SwRasterizer};
use mirui::text::TextEngine;

// Minimal MCU build: basic rects/blits/bitmap glyphs + arcs only, Flash bitmap font,
// zero Unicode/shaping tables, and CRISP quality.
let font = Font::from_static_bitmap(&MY_STATIC_A4_FONT);
let app = App::builder(surface)
    .rasterizer(SwRasterizer::BASIC.with_arc().with_quality(SwQuality::CRISP))
    .fonts(FontManager::new(MaxSize::Bytes(0), font))
    .text_engine(TextEngine::SIMPLE)
    .config(AppConfig::mcu_standard())
    .build();
```

---

## 2. Placing Hot Functions in Executable RAM (IRAM / ITCM / `.ramfunc`) {#executable-ram}

When code executes from external XIP Flash or wait-state internal Flash, moving `mirui`'s hottest functions into zero-wait executable RAM is often the single highest-impact firmware optimization. Select input sections directly in the firmware linker script according to your RAM budget:

### Hot-Module Tiers by RAM Budget {#hot-module-tiers}

| Tier | Typical Size | `mirui` Modules to Prioritize | Best For |
| --- | --- | --- | --- |
| **Minimal** | 15–25 KiB | `render::texture::pixels`, `sw::label::draw_binary`, `sw::rect_fill`, `ui::layout::solver::compute_snapshot_layout` | Tight on-chip SRAM MCUs or firmware coexisting with BLE/Wi-Fi stacks |
| **Balanced** | 45–60 KiB | Minimal tier plus `sw::label::draw_glyph_run`, `render::raster` (AET scanline), `font::mirx::raster`, `text::layout::try_layout`, `textflow::layout::push_line`, `render_system::paint::draw_tree_content`, `try_update_local_leaf_geometry` | PSRAM display boards with moderate RAM headroom or Cortex-M7 with 64 KiB ITCM |
| **Full Hot** | 150–200 KiB | Full 2D `sw` rasterizers, `font::mirx` (excluding cold `preflight_in`), `text::layout`, `textflow::layout`, `ui::layout::solver`, `render_system::{paint,damage,layout_snapshot}`, `widgets::text` | Dedicated HMI panels with ample internal RAM seeking peak frame rates |

### Generic GNU `ld` Placement Rules {#generic-ld-rules}

1. **Match `.literal.*` only where required by ISA**:
   - **Xtensa** (e.g. ESP32-S3): PC-relative `l32r` requires literal pools adjacent to functions—always write `*(.literal.<pattern> .text.<pattern>)`;
   - **RISC-V / ARM Cortex-M**: matching `*(.text.<pattern>)` is sufficient.
2. **Verify no cold setup code leaked into RAM**: inspect linked RAM symbols with `nm -S --size-sort -r` or `size -A` and exclude large one-shot initializers (such as asset preflight parsers).
3. **Check stack and heap headroom**: when executable RAM shares the same SRAM bank as heap and stack, re-measure peak stack and heap watermarks on the heaviest screen after every change.

---

## 3. Memory Bandwidth Walls and Cache Sizing {#memory-bandwidth-and-cache}

Always distinguish **CPU-bound** rendering from **memory-bandwidth-bound** rendering before rewriting pixel loops:

- **On-chip SRAM framebuffers**: hundreds of MB/s bandwidth—bottlenecks are typically CPU compute, I-Cache misses, or SPI display transfers;
- **External PSRAM / SDRAM framebuffers**: constrained by external bus frequency and width (for example, 80 MHz Quad SPI caps out at 40 MB/s raw). Under a **write-allocate D-Cache**, any dirty area larger than D-Cache triggers a 2× round-trip even for opaque `fill` (read cache line → overwrite → evict dirty line).

Standard checklist when hitting a memory wall:
1. Raise external memory clock and run a read/write integrity check;
2. Increase D-Cache size and cache line length (32 B → 64 B halves SPI command/wait overhead per byte and keeps medium dirty regions on-chip across overdraw passes);
3. Reduce dirty-rect area and overdraw (avoid redundant opaque background fills behind covered panels);
4. Offload large rectangle fills and blits to on-chip 2D hardware (`DMA2D` / `PXP`) via [`compose_backend!`](../porting.md#tier-3-hardware-acceleration) when available.

---

## 4. DMA and Dual-Core Display Flush Offload {#dma-and-multicore-flush}

Rendering and panel transfer are independent pipelines:
- **Zero-copy `PixelTransport` & `BandSurface`**: pair `BandSurface::ping_pong` (when a full framebuffer does not fit in SRAM) or `FramebufSurface::ping_pong` (Age-2 `BackbufferPersistence::DoubleBuffered`, avoiding inter-buffer mirror copies) with a [`PixelTransport`](../porting.md#band-surface-and-pixel-transport) so CPU rasterization of strip/frame `N + 1` overlaps hardware SPI/QSPI/LTDC DMA transfer of strip/frame `N`;
- **Single-core + callback DMA**: kick off asynchronous SPI/QSPI DMA inside `Surface::flush(area)` and wait for the previous transfer in the next frame's `begin_flush()`, avoiding busy waits while pixels stream to the panel;
- **Dual-core partitioning**: when both cores share the same external memory bus, splitting software rasterization across two cores rarely scales PSRAM throughput. The clean, lock-minimal split is **Core 0 dedicated to `mirui::App::try_step()` and Core 1 running LCD DMA flushes, touch I2C/SPI polling, networking, and sensor sampling**.

---

## 5. Practical Boundaries of SIMD Acceleration {#simd-boundaries}

Target SIMD extensions (Xtensa LX7 PIE, ARM Helium/NEON, RISC-V Vector) help only when pixel math—not the memory bus—is the bottleneck:
- **Opaque `fill` / `copy` in external PSRAM**: scalar 32-bit stores already saturate write-allocate PSRAM bandwidth (~`1.00×` speedup from 128-bit SIMD);
- **Where SIMD pays off**:
  1. **CPU-heavy alpha blending** (antialiased corners, translucent overlays, coverage glyphs): eliminates blend compute overhead down to the PSRAM memory floor (~`2×` even in PSRAM);
  2. **High-speed on-chip SRAM targets** (compact on-chip framebuffers or small SRAM strip buffers): unlocks **4×–8×** speedups on both `fill` and `blend`.
