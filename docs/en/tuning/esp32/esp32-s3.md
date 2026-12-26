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

**Full-hot preset (~+180 KiB IRAM, when Wi-Fi is off or internal RAM is plentiful; avoids pulling cold VM/Builder symbols and retains 50+ KiB stack headroom)**:

```txt
*(.literal.*5mirui6render7texture6pixels* .text.*5mirui6render7texture6pixels*)
*(.literal.*5mirui6render8backends2sw5label* .text.*5mirui6render8backends2sw5label*)
*(.literal.*5mirui6render8backends2sw9rect_fill* .text.*5mirui6render8backends2sw9rect_fill*)
*(.literal.*5mirui6render8backends2sw11rect_stroke* .text.*5mirui6render8backends2sw11rect_stroke*)
*(.literal.*5mirui6render8backends2sw3arc* .text.*5mirui6render8backends2sw3arc*)
*(.literal.*5mirui6render8backends2sw4path* .text.*5mirui6render8backends2sw4path*)
*(.literal.*5mirui6render8backends2sw7quad_aa* .text.*5mirui6render8backends2sw7quad_aa*)
*(.literal.*5mirui6render8backends2sw9blit_fast* .text.*5mirui6render8backends2sw9blit_fast*)
*(.literal.*5mirui6render8backends2sw13blit_dispatch* .text.*5mirui6render8backends2sw13blit_dispatch*)
*(.literal.*5mirui6render8backends2sw15blit_fractional* .text.*5mirui6render8backends2sw15blit_fractional*)
*(.literal.*5mirui6render8backends2swNt*SwRenderer4draw* .text.*5mirui6render8backends2swNt*SwRenderer4draw*)
*(.literal.*5mirui6render8backends2swNt*SwRenderer*submit* .text.*5mirui6render8backends2swNt*SwRenderer*submit*)
*(.literal.*5mirui6render8backends2swNt*SwRenderer18dispatch_glyph_run* .text.*5mirui6render8backends2swNt*SwRenderer18dispatch_glyph_run*)
*(.literal.*5mirui6render8backends2swNt*SwRenderer16draw_transformed* .text.*5mirui6render8backends2swNt*SwRenderer16draw_transformed*)
*(.literal.*5mirui6render8backends2swNt*SwRenderer13dispatch_line* .text.*5mirui6render8backends2swNt*SwRenderer13dispatch_line*)
*(.literal.*5mirui6render6raster* .text.*5mirui6render6raster*)
*(.literal.*5mirui6render4font4mirx*RasterStrike* .text.*5mirui6render4font4mirx*RasterStrike*)
*(.literal.*5mirui4text6layout*try_layout* .text.*5mirui4text6layout*try_layout*)
*(.literal.*8textflow6layout* .text.*8textflow6layout*)
*(.literal.*5mirui2ui6layout4flex* .text.*5mirui2ui6layout4flex*)
*(.literal.*5mirui2ui13render_system5paint* .text.*5mirui2ui13render_system5paint*)
*(.literal.*5mirui2ui13render_system15layout_snapshot*try_update_local_leaf_geometry* .text.*5mirui2ui13render_system15layout_snapshot*try_update_local_leaf_geometry*)
*(.literal.*5mirui2ui7widgets4text11text_render6render* .text.*5mirui2ui7widgets4text11text_render6render*)
*(.literal.*5mirui2ui7widgets4text16text_measurement* .text.*5mirui2ui7widgets4text16text_measurement*)
*(.literal.*5mirui2ui7widgets4text16draw_text_layout* .text.*5mirui2ui7widgets4text16draw_text_layout*)
*(.literal.*5mirui2ui7widgets5image12image_render6render* .text.*5mirui2ui7widgets5image12image_render6render*)
*(.literal.*5mirui2ui7widgets9lazy_list9reconcile* .text.*5mirui2ui7widgets9lazy_list9reconcile*)
```

Inspect `.rwtext` and stack headroom after linking with `xtensa-esp32s3-elf-size -A <elf>`.

### 4. Dual-Core Offload, PIE SIMD Boundaries, and `-Os` vs `-O3` {#esp32-s3-dual-core-pie}

- **Dual-core split**: dedicate Core 0 to `App::try_step()` and run QSPI LCD DMA flushes, touch I2C polling, and telemetry sampling on Core 1; avoid concurrent PSRAM framebuffer writes from both cores on the shared MSPI0 bus.
- **PIE 128-bit SIMD boundary**: routing `ee.vst.128.ip` / `ee.vld.128.ip` via `compose_backend!` reaches **`1,536 MPix/s`** (`57.7×` scalar) on on-chip SRAM solid fills, whereas against a full `360×360` Quad PSRAM framebuffer sequential fills already saturate the MSPI0 bus (`8.42 MPix/s`, `~1.0×`), leaving full-frame throughput bounded by rounded/text/vector rasterization and bus bandwidth.
- **Combine `opt-level = "s"` with `lto = true` (Fat LTO)**: on `esp-hal 1.3.0+`, enabling Fat LTO accelerates cross-crate hot loops such as ECS iteration by **`2.4×`** (`491.9 µs → 201.9 µs`), while keeping `opt-level = "s"` avoids the ~50% Flash bloat and I-Cache pressure introduced by `opt-level = 3`.

---

## Hardware Profiles & Silicon Benchmarks {#profile-esp32-s3}

All 21 `mirui-bench` workloads below were captured directly on **ESP32-S3 rev v0.1** (240 MHz Xtensa LX7, 8 MiB QIO 80 MHz Flash, 8 MiB Quad PSRAM, `lto = true`):

- **`Embedded (360×360)` ladder (6 PSRAM full-frame steps + on-chip `BandSurface` + Embedded Crisp)**: Under Standard quality, full-frame PSRAM tuning lifts `mirui Score v1` from **E-143** to **E-207** (`+44.8%`, `308.2 KiB` peak PSRAM). Switching to **`BandSurface` 40-line on-chip SRAM strips** (`28.1 KiB` strip buffer with early path/stroke band culling) climbs further to **E-240** (**`+67.8%`** over default, Stability `98/100`, `174.3 KiB` IRAM, `22.1 KiB` static SRAM, `107.7 KiB` peak on-chip heap) while slashing peak PSRAM by **`73.5%`** down to **`81.8 KiB`**. Enabling the [Embedded Crisp profile](../ui-and-rendering.md#embedded-crisp) (1:1 multi-strike `A4` fonts + `SwQuality::CRISP` + `TextEngine::SIMPLE` + `quad-aa` off) reaches **E-373** (**`+55.4%`** over optimal Standard, **`+160.8%`** over default, Stability **`99/100`**, peak PSRAM **`74.5 KiB`** / `-75.8%`), pushing `scene_orbit_cockpit` past **`30.6 FPS`**, `scene_media_console` to **`21.9 FPS`**, `cap_text_layout` to **`31.3 FPS`**, `cap_scroll_lazylist` to **`21.6 FPS`**, and `vm_parity_orbit_cockpit` to **`64.6 FPS`**.
- **`Compact (128×128)` on-chip SRAM framebuffer (4 standard steps + Embedded Crisp)**: Standard `mirui Score v1` climbs from **C-551** to **C-693** (`+25.8%`, Frame Stability `98/100`, `109.3 KiB` peak on-chip heap including the `32 KiB` framebuffer). Embedded Crisp (with `TextEngine::SIMPLE`) pushes total score to **C-940** (**`+35.6%`** over optimal Standard, **`+70.6%`** over default) with only **`48%`** composite UI CPU load @30Hz (`52%` headroom for Wi-Fi/BLE), reaching **`70.8 FPS`** on `scene_orbit_cockpit`, **`60.9 FPS`** on `scene_media_console`, **`102.5 FPS`** on `cap_text_layout`, and **`80.0 FPS`** on `cap_scroll_lazylist`.

Switch between screen tiers and optimization steps below to inspect layer deltas, or expand any row for golden snapshots, dirty-rect overlays, 6-phase timing breakdowns, and Rust source snippets:

<TuningBenchmark profile="esp32-s3" />

- **Board-specific notes**: add `### <Board Model>` subsections below when a commercial kit (such as Waveshare, M5Stack, or ALIENTEK boards) requires specific Octal PSRAM timing, QSPI pinout, or panel refresh tweaks.
