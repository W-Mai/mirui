# ESP32 Family Overview {#esp32-family}

This section collects firmware-side tuning guides for Espressif ESP32 chips running `esp-hal` + `no_std`. Read [UI, Layout & Rendering](../ui-and-rendering.md) and [Build, Memory & Bus](../build-and-memory.md) first for chip-agnostic principles, then open your specific SoC page below.

---

## SoC Architecture & Primary Tuning Levers {#esp32-matrix}

| SoC | CPU Architecture & Clock | Memory Topology | Primary Tuning Levers | Detailed Guide |
| --- | --- | --- | --- | --- |
| **ESP32-S31** | Dual-core RISC-V RV32IMAFC (320 MHz, FPU, hardware 2D PPA) | 512 KiB HP SRAM + 16 MiB Octal PSRAM (250 MHz / 500 MHz MPLL, `code_in_psram`) | Full-frame Octal PSRAM + targeted HP SRAM `.rwtext`, `PixelBlitter` PPA fill/blend + `DMA_AXI` Age-1 scroll blit, 20-row HP SRAM QSPI `RAMWRC` multi-band flush, `opt-level = "s"` + `esp-hal = 3` | [ESP32-S31 Tuning Guide](esp32-s31.md) |
| **ESP32-S3** | Dual-core Xtensa LX7 (240 MHz, PIE 128-bit SIMD) | ~512 KiB on-chip SRAM + external Quad/Octal PSRAM (shared MSPI0) | Flash QIO + PSRAM 80 MHz, 64 KiB/64 B D-Cache, `rwtext_hook.x` IRAM placement, dual-core flush offload | [ESP32-S3 Tuning Guide](esp32-s3.md) |
| **ESP32-C3** | Single-core RISC-V RV32IMC (160 MHz, no `A` atomics) | 400 KiB on-chip SRAM (no PSRAM) | Static BSS framebuffer, compact 15–25 KiB `.rwtext`, strict heap budget, no-atomic build check | [ESP32-C3 Tuning Guide](esp32-c3.md) |

---

## Shared ESP32 Engineering Rules {#esp32-common-rules}

1. **Pass explicit Flash mode and frequency**: always invoke `espflash` with `--flash-mode qio --flash-freq 80mhz` on modules that support QIO 80 MHz so flashing does not silently fall back to ~1.5× slower `DIO 40 MHz`.
2. **Start with `opt-level = "s"`, default 2D `affine()`, and compiled-out logs**: ESP32 I-Caches are small (16–32 KiB); compact code consistently outperforms aggressive unrolling under `opt-level = 3`. Pure `no_std` builds already default to 2D `affine()` (call `.projective()` only when 3D perspective is needed; if `std` is enabled, call `.affine()` explicitly to lock 2D), and release firmware should enable `log-max-level-off`.
3. **Align pixel format at the framebuffer**: for SPI / QSPI RGB565 panels, configure `ColorFormat::RGB565Swapped` so pixels are stored in wire byte order and handed straight to DMA without a swap loop.
4. **Linker section syntax by ISA (`rwtext_hook.x`)**:
   - **Xtensa (ESP32 / ESP32-S2 / ESP32-S3)**: constant pools live in `.literal.*`, so pair `.literal.*` with `.text.*` in every rule;
   - **RISC-V (ESP32-C3 / ESP32-C6 / ESP32-S31 / ESP32-P4)**: match `.text.*` directly without `.literal.*`.

---

## Silicon Performance Overview {#esp32-benchmarks}

The leaderboard below automatically aggregates the **optimal tuned state** of every ESP32 device profile found in `docs/data/benchmarks/`, ranked cleanly within each viewport tier. Open any chip page to inspect its step-by-step optimization ladder, 6-phase stacks, golden snapshots, dirty-rect overlays, and Rust benchmark snippets. Dropping a new chip profile JSON automatically updates this table.

<TuningBenchmark overview family="esp32" />

---

## Chip & Board Pages {#esp32-chips}

- **[ESP32-S31](esp32-s31.md)**: 320 MHz dual-core RV32IMAFC + 250 MHz Octal PSRAM (`code_in_psram`), hardware 2D PPA + `DMA_AXI` Age-1 scroll blitting, Core 1 80 MHz QSPI `RAMWRC` multi-band flush, 60 Hz TE-locked 480×480 HiDPI scroll engineering, and 42% firmware-size/boot optimization.
- **[ESP32-S3](esp32-s3.md)**: four-layer PSRAM display board recipe, 64 KiB/64 B D-Cache, lean vs full IRAM presets, dual-core flush split, and PIE SIMD bus-wall boundaries.
- **[ESP32-C3](esp32-c3.md)**: on-chip SRAM framebuffer layout, compact 15–25 KiB `.rwtext` preset, RV32IMC no-atomic verification, and BLE headroom guidance.
