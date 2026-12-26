# ESP32-C3 Tuning Guide {#esp32-c3}

**Hardware profile**: 160 MHz single-core RISC-V (RV32IMC without the `A` atomic extension), 400 KiB on-chip SRAM (no external PSRAM), 16 KiB I-Cache, typically paired with `128×128` to `240×240` SPI TFT panels.

Because the framebuffer lives in zero-wait on-chip SRAM, ESP32-C3 avoids PSRAM bus walls; its primary constraints are **total on-chip SRAM headroom** (especially alongside BLE or Wi-Fi stacks) and **Flash XIP thrashing** on the 16 KiB I-Cache.

---

## Key Firmware Configuration {#esp32-c3-recipe}

### 1. Keep Heap, Static Buffers, and Code Compact {#esp32-c3-memory}

- Strip unused features: `default-features = false`, `log-max-level-off`, `opt-level = "s"`, and `AppConfig::mcu_standard()` (pure `no_std` already defaults to 2D affine rendering without 3D projection);
- Place the framebuffer in static `#[repr(C, align(32))]` BSS (e.g., `128×128×2 = 32 KiB`) with `ColorFormat::RGB565Swapped` for zero-swap SPI DMA transfers.

### 2. Keep `.rwtext` Lean (15–25 KiB) {#esp32-c3-iram}

RISC-V does not require `.literal.*`. Restrict IRAM placement to the hottest pixel and layout loops to preserve SRAM for stacks, heap, and wireless buffers:

```txt
/* rwtext_hook.x — Compact ESP32-C3 preset (~15–25 KiB, leaves SRAM for stack & BLE) */
*(.text.*5mirui6render7texture6pixels*)
*(.text.*5mirui6render8backends2sw5label*draw_binary*)
*(.text.*5mirui6render8backends2sw9rect_fill*)
*(.text.*5mirui2ui6layout4flex*compute_node*)
```

### 3. Verify the No-Atomic Target {#esp32-c3-atomics}

`riscv32imc-unknown-none-elf` has no `A` atomic extension. Verify cross-compilation after upgrading dependencies or modifying low-level synchronization code:

```bash
cargo build --lib --no-default-features --features quad-aa --target riscv32imc-unknown-none-elf
```

---

## Silicon Benchmarks & Reference Projects {#profile-esp32-c3}

All 21 `mirui-bench` workloads below were captured directly on **ESP32-C3 rev v0.4** (160 MHz RV32IMC, 4 MiB QIO 80 MHz Flash, 400 KiB on-chip SRAM with zero external PSRAM):

- **`Compact (128×128)` on-chip 32 KiB full framebuffer**: Under Standard quality, placing hot rasterizer, glyph, `SnapshotTree` flex, and iterative paint loops into on-chip SRAM `.rwtext` (IRAM `2.6 KiB → 68.4 KiB`, `20.5 KiB` static SRAM, `136.5 KiB` peak heap, `32.0 KiB` stack headroom) lifts `mirui Score v1` from **C-388** to **C-467** (`+20.4%`, Stability `98/100`). Enabling the [Embedded Crisp profile](../ui-and-rendering.md#embedded-crisp) (1:1 multi-strike `A4` fonts + `SwQuality::CRISP` + `TextEngine::SIMPLE` + `quad-aa` off) reaches **C-588** (`132.9 KiB` peak heap), pushing all three composite UI scenes past 30 FPS (`~83%` composite CPU load @30Hz: `scene_orbit_cockpit` **`35.6 FPS`**, `scene_chrono_dial` **`39.1 FPS`**, `scene_media_console` **`34.0 FPS`**), lifting `cap_text_layout` to **`73.1 FPS`** and `cap_scroll_lazylist` to **`46.3 FPS`**, and running `vm_parity_orbit_cockpit` at **`36.1 FPS`**.
- **`Embedded (360×360)` zero-PSRAM `BandSurface` 16-line on-chip strips**: A full `360×360` framebuffer (`253.1 KiB`) does not fit inside ESP32-C3's 400 KiB SRAM; switching to **`11.2 KiB` (16-line) `BandSurface` strips** with early path/stroke band culling unlocks all 21 `360×360` benchmarks with zero PSRAM and 100% 0-LSB golden hash parity—scoring **E-118** under Standard quality (`165.2 KiB` peak heap, `32.2 KiB` stack headroom) and **E-155** under Embedded Crisp with `TextEngine::SIMPLE` (`+31.4%`, `156.4 KiB` peak heap, `32.3 KiB` stack headroom, **`13.8 FPS`** on `cap_text_layout`, **`33.7 FPS`** on `vm_parity_orbit_cockpit`).

Switch tiers, toggle **CPU / Mem**, or expand any row to inspect target-FPS CPU load, peak heap, steady-state allocations, golden snapshots, dirty-rect overlays, and Rust source snippets:

<TuningBenchmark profile="esp32-c3" />

- **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)** (ESP32-C3 Super Mini + ST7735S `128×128` 26 MHz SPI): an on-chip 32 KiB framebuffer with partial dirty refreshes reaches up to **160 FPS**.
- **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)** (same board running concurrent BLE GATT via `esp-radio` + `trouble-host`): keep `.rwtext` minimal and prioritize stack and heap headroom alongside radio buffers.
