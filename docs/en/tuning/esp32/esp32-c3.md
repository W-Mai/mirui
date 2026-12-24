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

All 21 `Compact (128×128)` benchmarks below were captured directly on **ESP32-C3 rev v0.4** (160 MHz RV32IMC, 4 MiB QIO 80 MHz Flash, on-chip 32 KiB `RGB565Swapped` framebuffer). Under Standard quality, placing hot pixel, rasterizer, glyph decode, and Flexbox paths into on-chip SRAM `.rwtext` (IRAM `2.6 KiB → 65.4 KiB`, `17.5 KiB` static SRAM, `138.9 KiB` peak on-chip heap) lifts `mirui Score v1` from **C-355** to **C-451** (`+27.0%`, Stability `98/100`). Enabling the [Embedded Crisp profile](../ui-and-rendering.md#embedded-crisp) (1:1 multi-strike `A4` fonts + `SwQuality::CRISP` + `quad-aa` off) lifts total score to **C-588** (**`+30.4%`** over optimal Standard, **`+65.6%`** over default), pushing all three composite UI scenes above 30 FPS (`~82%` composite CPU load @30Hz: `scene_orbit_cockpit` **`38.2 FPS`**, `scene_chrono_dial` **`40.4 FPS`**, `scene_media_console` **`31.9 FPS`**), lifting `cap_text_layout` to **`67.7 FPS`** and `cap_scroll_lazylist` to **`42.9 FPS`**, and running `vm_parity_orbit_cockpit` at **`34.3 FPS`**. Because ESP32-C3 has no PSRAM and 400 KiB total SRAM (~354 KiB usable), a full `Embedded (360×360)` framebuffer (259 KiB FB plus ~180 KiB ECS/text/VM heap and stack ≈ 457 KiB) does not fit on-chip; only the `Compact (128×128)` tier applies to full-framebuffer benchmarking here (larger displays on ESP32-C3 require strip rendering). Switch to **CPU / Mem** or expand any row to inspect target-FPS CPU load, peak heap, steady-state allocations, golden snapshots, dirty-rect overlays, and Rust source snippets:

<TuningBenchmark profile="esp32-c3" />

- **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)** (ESP32-C3 Super Mini + ST7735S `128×128` 26 MHz SPI): an on-chip 32 KiB framebuffer with partial dirty refreshes reaches up to **160 FPS**.
- **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)** (same board running concurrent BLE GATT via `esp-radio` + `trouble-host`): keep `.rwtext` minimal and prioritize stack and heap headroom alongside radio buffers.
