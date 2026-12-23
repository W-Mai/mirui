# ESP32-S3 Tuning Guide {#esp32-s3}

**Hardware profile**: 240 MHz dual-core Xtensa LX7 (with PIE 128-bit SIMD), external Flash XIP and Quad/Octal PSRAM sharing the MSPI0 bus, configurable 16/32 KiB I-Cache and 16/32/64 KiB D-Cache (up to 64 B lines), and ~300+ KiB shared on-chip D/IRAM.

On PSRAM display boards, frame time is typically dominated by **MSPI0 shared-bus contention** (Flash instruction fetches colliding with PSRAM pixel writes) and **D-Cache pressure** under the default `32 KiB / 32 B` setting. Applying the four firmware layers below addresses those bottlenecks in order.

---

## Four-Layer Firmware Recipe {#esp32-s3-recipe}

### 1. Flash QIO 80 MHz + PSRAM 80 MHz (With Integrity Check) {#esp32-s3-flash-psram}

- Always pass `--flash-mode qio --flash-freq 80mhz` to `espflash`; silently falling back to `DIO 40 MHz` slows Flash XIP by ~1.5×.
- `esp-hal`'s `PsramConfig::default()` runs at `40 MHz`. Explicitly raise it to `Freq80m`:

```rust
esp_alloc::psram_allocator!(
    peripherals.PSRAM,
    esp_hal::psram,
    esp_hal::psram::PsramConfig {
        mode: esp_hal::psram::PsramMode::QuadSpi, // use OctalSpi on Octal modules
        flash_frequency: esp_hal::psram::FlashFreq::FlashFreq80m,
        ram_frequency: esp_hal::psram::SpiRamFreq::Freq80m,
        ..Default::default()
    }
);
```

> [!WARNING]
> **Verify integrity after raising PSRAM clock—especially on Octal PSRAM**: in `esp-hal 1.1.x`, the Quad PSRAM path executes `mspi_timing_psram_tuning()`, whereas automatic timing tuning on the Octal PSRAM path is not yet enabled. Always run a full-framebuffer read/write check on your board before shipping `Freq80m` (and avoid enabling `Freq120m` without timing tuning):

```rust
fn verify_psram_integrity(buf: &mut [u8]) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b = ((i.wrapping_mul(131) ^ (i >> 7)) & 0xFF) as u8;
    }
    let mut bad = 0u32;
    for (i, &b) in buf.iter().enumerate() {
        let want = ((i.wrapping_mul(131) ^ (i >> 7)) & 0xFF) as u8;
        if b != want {
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "PSRAM integrity check failed");
}
```

### 2. Enable 64 KiB D-Cache + 64 B Cache Lines (Zero Internal Heap Cost) {#esp32-s3-dcache}

`esp-hal`'s linker layout already reserves the upper 64 KiB (`0x3FCF0000..0x3FD00000`) above static DRAM, so upgrading from the `32KB/32B` default to **`64KB/64B`** costs **zero bytes of static internal heap** while keeping ~56 KiB dirty regions on-chip across overdraw passes and doubling PSRAM burst efficiency:

```toml
# Firmware .cargo/config.toml
[env]
ESP_HAL_CONFIG_DATA_CACHE_SIZE = "64KB"
ESP_HAL_CONFIG_DATA_CACHE_LINE_SIZE = "64B"
```

### 3. Place Hot Functions in IRAM via `esp-hal`'s `rwtext_hook.x` {#esp32-s3-iram}

Moving hot rendering, glyph, and layout code out of Flash XIP eliminates both I-Cache misses and MSPI0 bus contention:

1. Enable the built-in hook in `.cargo/config.toml`:
   ```toml
   [env]
   ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"
   ```
2. Add the crate directory to linker search paths in `build.rs` (keeping `-Tlinkall.x` last):
   ```rust
   fn main() {
       println!(
           "cargo:rustc-link-search={}",
           std::env::var("CARGO_MANIFEST_DIR").unwrap()
       );
       println!("cargo:rerun-if-changed=rwtext_hook.x");
       println!("cargo:rustc-link-arg=-Tlinkall.x");
   }
   ```
3. Pick a `rwtext_hook.x` preset matching your RAM budget (**Xtensa requires pairing `.literal.*` with `.text.*`**):

**Lean preset (~+45 KiB IRAM, Wi-Fi / BLE friendly)**:

```txt
*(.literal.*5mirui6render7texture6pixels* .text.*5mirui6render7texture6pixels*)
*(.literal.*5mirui6render8backends2sw5label*draw_binary* .text.*5mirui6render8backends2sw5label*draw_binary*)
*(.literal.*5mirui6render8backends2sw5label*draw_glyph_run* .text.*5mirui6render8backends2sw5label*draw_glyph_run*)
*(.literal.*5mirui6render8backends2sw9rect_fill* .text.*5mirui6render8backends2sw9rect_fill*)
*(.literal.*5mirui6render6raster*aet* .text.*5mirui6render6raster*aet*)
*(.literal.*5mirui6render6raster*flatten_into* .text.*5mirui6render6raster*flatten_into*)
*(.literal.*5mirui6render6raster*accumulate_* .text.*5mirui6render6raster*accumulate_*)
*(.literal.*5mirui6render6raster*sort_crossings* .text.*5mirui6render6raster*sort_crossings*)
*(.literal.*5mirui6render4font4mirx*6raster* .text.*5mirui6render4font4mirx*6raster*)
*(.literal.*5mirui4text6layout*try_layout* .text.*5mirui4text6layout*try_layout*)
*(.literal.*8textflow6layout*push_line* .text.*8textflow6layout*push_line*)
*(.literal.*5mirui2ui6layout4flex*compute_node* .text.*5mirui2ui6layout4flex*compute_node*)
*(.literal.*5mirui2ui7widgets4text11text_render6render* .text.*5mirui2ui7widgets4text11text_render6render*)
*(.literal.*5mirui2ui13render_system5paint*draw_tree_content* .text.*5mirui2ui13render_system5paint*draw_tree_content*)
*(.literal.*5mirui2ui13render_system15layout_snapshot30try_update_local_leaf_geometry* .text.*5mirui2ui13render_system15layout_snapshot30try_update_local_leaf_geometry*)
```

**Full-hot preset (~+190 KiB IRAM, when Wi-Fi is off or internal RAM is plentiful)**:

```txt
*(.literal.*5mirui6render7texture6pixels* .text.*5mirui6render7texture6pixels*)
*(.literal.*5mirui6render8backends2sw5label* .text.*5mirui6render8backends2sw5label*)
*(.literal.*5mirui6render8backends2sw9rect_fill* .text.*5mirui6render8backends2sw9rect_fill*)
*(.literal.*5mirui6render8backends2sw11rect_stroke* .text.*5mirui6render8backends2sw11rect_stroke*)
*(.literal.*5mirui6render8backends2sw3arc* .text.*5mirui6render8backends2sw3arc*)
*(.literal.*5mirui6render8backends2sw6circle* .text.*5mirui6render8backends2sw6circle*)
*(.literal.*5mirui6render8backends2sw9blit_fast* .text.*5mirui6render8backends2sw9blit_fast*)
*(.literal.*5mirui6render6raster*aet* .text.*5mirui6render6raster*aet*)
*(.literal.*5mirui6render4font4mirx* .text.*5mirui6render4font4mirx*)
*(.literal.*5mirui4text6layout* .text.*5mirui4text6layout*)
*(.literal.*8textflow6layout* .text.*8textflow6layout*)
*(.literal.*5mirui2ui6layout4flex* .text.*5mirui2ui6layout4flex*)
*(.literal.*5mirui2ui13render_system5paint* .text.*5mirui2ui13render_system5paint*)
*(.literal.*5mirui2ui13render_system6damage* .text.*5mirui2ui13render_system6damage*)
*(.literal.*5mirui2ui13render_system15layout_snapshot* .text.*5mirui2ui13render_system15layout_snapshot*)
*(.literal.*5mirui2ui7widgets4text* .text.*5mirui2ui7widgets4text*)
```

Inspect `.rwtext` and stack headroom after linking with `xtensa-esp32s3-elf-size -A <elf>`.

### 4. Dual-Core Offload, PIE SIMD Boundaries, and `-Os` vs `-O3` {#esp32-s3-dual-core-pie}

- **Dual-core split**: dedicate Core 0 to `App::try_step()` and run QSPI LCD DMA flushes, touch I2C polling, and telemetry sampling on Core 1; avoid concurrent PSRAM framebuffer writes from both cores on the shared MSPI0 bus.
- **PIE 128-bit SIMD boundary**: against a full `360×360` PSRAM framebuffer, opaque `fill` and `copy` already hit the MSPI0 memory wall (`~1.0×`), whereas alpha `blend` (`~2×`) and on-chip SRAM targets (`~4.6×` for `fill`, `~7.7×` for `blend`) gain substantially.
- **Prefer `opt-level = "s"` over `3`**: switching to `opt-level = 3` expands the image by ~50% (`1.09 MiB → 1.64 MiB`), adding Flash I-Cache pressure that regresses text, dashboard, and touch frames on real hardware despite minor gains on pure vector loops.

---

## Hardware Profiles & Silicon Benchmarks {#profile-esp32-s3}

All 21 `mirui-bench` workloads below were captured directly on **ESP32-S3 rev v0.1** (240 MHz Xtensa LX7, 8 MiB QIO 80 MHz Flash, 8 MiB Quad PSRAM). Across the `Embedded (360×360)` PSRAM optimization ladder, `mirui Score v1` rises from **137** to **176** (`+28.5%`, Stability `99/100`), `scene_orbit_cockpit` climbs from `11.0 FPS` to **`16.2 FPS`** (`+47%`), and PSRAM sequential fill throughput more than doubles from `3.90` to `8.42 MPix/s`. On the `Compact (128×128)` internal-SRAM tier for apples-to-apples comparison against ESP32-C3, ESP32-S3 reaches **`mirui Score v1 = 535`** (`scene_orbit_cockpit` **`45.5 FPS`**, `scene_chrono_dial` **`40.6 FPS`**, `scene_media_console` **`30.7 FPS`**). Switch layers below to inspect baseline speedups, or expand any row for golden snapshots, dirty-rect overlays, 6-phase timing breakdowns, and Rust source snippets:

<TuningBenchmark profile="esp32-s3" />

- **Board-specific notes**: add `### <Board Model>` subsections below when a commercial kit (such as Waveshare, M5Stack, or ALIENTEK boards) requires specific Octal PSRAM timing, QSPI pinout, or panel refresh tweaks.
