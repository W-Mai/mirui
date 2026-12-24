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

All 21 `Compact (128×128)` benchmarks below were captured directly on **ESP32-C3 rev v0.4** (160 MHz RV32IMC, 4 MiB QIO 80 MHz Flash, on-chip 32 KiB `RGB565Swapped` framebuffer). Placing hot pixel, rasterizer, glyph decode, and Flexbox paths into on-chip SRAM `.rwtext` lifts `mirui Score v1` from **C-367** to **C-412** (`+12.3%`, Stability `97/100`), pushes `scene_orbit_cockpit` from `24.1 FPS` to **`31.7 FPS`** (`+31.5%`) and `scene_chrono_dial` from `28.0 FPS` to **`32.4 FPS`** (`100%` of frames within the 30 FPS budget), and runs `vm_parity_orbit_cockpit` at `25.6 FPS` (`1.15×` vs native). Because ESP32-C3 has no PSRAM and 400 KiB total SRAM (~354 KiB usable), a full `Embedded (360×360)` framebuffer (259 KiB FB plus ~180 KiB ECS/text/VM heap and stack ≈ 457 KiB) does not fit on-chip; only the `Compact (128×128)` tier applies to full-framebuffer benchmarking here (larger displays on ESP32-C3 require strip rendering). Click any row to inspect the golden framebuffer snapshot, dirty-rect overlay, 6-phase timing breakdown, and Rust benchmark snippet:

<TuningBenchmark profile="esp32-c3" />

- **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)** (ESP32-C3 Super Mini + ST7735S `128×128` 26 MHz SPI): an on-chip 32 KiB framebuffer with partial dirty refreshes reaches up to **160 FPS**.
- **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)** (same board running concurrent BLE GATT via `esp-radio` + `trouble-host`): keep `.rwtext` minimal and prioritize stack and heap headroom alongside radio buffers.
