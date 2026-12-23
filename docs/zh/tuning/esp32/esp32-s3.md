# ESP32-S3 调优指南 {#esp32-s3}

**硬件特征**：240 MHz 双核 Xtensa LX7（带 PIE 128-bit SIMD）、片外 Flash XIP 与 Quad/Octal PSRAM 共用 MSPI0 总线、可配置 16/32 KiB I-Cache 与 16/32/64 KiB D-Cache（最高 64 B 缓存行）、约 300+ KiB 可用片上共享 D/IRAM。

外置 PSRAM 屏板的核心瓶颈几乎总是 **MSPI0 共享总线争抢**（Flash 取指与 PSRAM 像素读写互相阻塞）以及 **32 KiB/32 B 默认 D-Cache 命中不足**。按以下四层依次落地即可显著释放帧率。

---

## 四层工程侧调优配置 {#esp32-s3-recipe}

### 1. Flash QIO 80 MHz + PSRAM 80 MHz（含完整性自检） {#esp32-s3-flash-psram}

- 烧录时显式指定 `--flash-mode qio --flash-freq 80mhz`，避免 `espflash` 回退到慢约 1.5× 的 `DIO 40 MHz`；
- `esp-hal` 的 `PsramConfig::default()` 默认跑在 `40 MHz`，显式提至 `Freq80m`：

```rust
esp_alloc::psram_allocator!(
    peripherals.PSRAM,
    esp_hal::psram,
    esp_hal::psram::PsramConfig {
        mode: esp_hal::psram::PsramMode::QuadSpi, // Octal 模组选 OctalSpi
        flash_frequency: esp_hal::psram::FlashFreq::FlashFreq80m,
        ram_frequency: esp_hal::psram::SpiRamFreq::Freq80m,
        ..Default::default()
    }
);
```

> [!WARNING]
> **Octal PSRAM 切频必检**：在 `esp-hal 1.1.x` 中，Quad PSRAM 路径已执行 `mspi_timing_psram_tuning()`，而 Octal PSRAM 路径的自动 timing tuning 尚未启用。无论是 Quad 还是 Octal 模组，切到 `Freq80m` 后务必在目标板上跑一遍整张帧缓冲读写校验（且不要在无 timing tuning 时盲开 `Freq120m`）：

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

### 2. 启用 64 KiB D-Cache + 64 B Cache Line（零内部堆代价） {#esp32-s3-dcache}

`esp-hal` 链接脚本已在顶端为 D-Cache 预留 64 KiB 地址区间（`0x3FCF0000..0x3FD00000`），从默认的 `32KB/32B` 升到 `64KB/64B` **不会减少可用内部静态堆**，却能让约 56 KiB 级中等脏区完整留在缓存内完成多层绘制并减半 SPI 突发事务开销：

```toml
# 固件工程 .cargo/config.toml
[env]
ESP_HAL_CONFIG_DATA_CACHE_SIZE = "64KB"
ESP_HAL_CONFIG_DATA_CACHE_LINE_SIZE = "64B"
```

### 3. 通过 `esp-hal` 内置 `rwtext_hook.x` 将热函数放入 IRAM {#esp32-s3-iram}

将高频渲染、字形与布局函数迁出 Flash XIP 可同时消除 I-Cache miss 与 MSPI0 总线争抢。在固件工程完成三步接入：

1. `.cargo/config.toml` 开启钩子：
   ```toml
   [env]
   ESP_HAL_CONFIG_USE_RWTEXT_LD_HOOK = "true"
   ```
2. `build.rs` 添加搜索路径（保持 `-Tlinkall.x` 在最后）：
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
3. 按剩余内部 RAM 预算二选一放入 `rwtext_hook.x`（**Xtensa 必须成对放 `.literal.*` 与 `.text.*`**）：

**轻量档（约 +45 KiB IRAM，Wi-Fi / BLE 射频工程友好）**：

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

**满血档（约 +190 KiB IRAM，无 Wi-Fi 或内部 RAM 充裕时使用）**：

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

编译后请用 `xtensa-esp32s3-elf-size -A <elf>` 核对 `.rwtext` 与栈预留空间。

### 4. 双核刷屏、PIE SIMD 边界与编译选项取舍 {#esp32-s3-dual-core-pie}

- **双核分工**：Core 0 专注跑 `App::try_step()`，Core 1 跑 QSPI LCD DMA 刷屏 + 触控 I2C + 采样；避免双核同时向 PSRAM 帧缓冲并写争抢 MSPI0。
- **PIE 128-bit SIMD 收益边界**：在 `360×360` PSRAM 全屏帧缓冲下，不透明 `fill` 与 `copy` 已触达 MSPI0 总线带宽上限（SIMD 增益接近 `1.0×`）；而带 Alpha 混合（约 `2×`）以及片上 SRAM 缓冲目标（`fill` 约 `4.6×`、`blend` 约 `7.7×`）能获得显著加速。
- **`opt-level = "s"` 优于 `3`**：在同板开启 `opt-level = 3` 会使镜像体积膨胀约 50%（`1.09 MiB → 1.64 MiB`），加大 Flash I-Cache 压力，仅纯矢量圆环略有收益，多数文本、仪表盘与交互场景反而倒退。

---

## 实机基准与开发板档案 {#profile-esp32-s3}

以下数据在 **ESP32-S3 rev v0.1**（240 MHz Xtensa LX7、8 MiB QIO 80 MHz Flash、8 MiB Quad PSRAM）上运行 `mirui-bench` 全部 21 项标准基准逐层采集：在 `Embedded (360×360)` 外置 PSRAM 帧缓冲下，叠加五级调优后 `mirui Score v1` 从 **137** 升至 **176**（`+28.5%`，稳定性 `99/100`），`scene_orbit_cockpit` 从 `11.0 FPS` 升至 **`16.2 FPS`**（`+47%`），PSRAM 顺序填充吞吐由 `3.90` 翻倍至 `8.42 MPix/s`；同板切至 `Compact (128×128)` 片上 SRAM 同口径时 `mirui Score v1` 达 **535**（`scene_orbit_cockpit` **`45.5 FPS`**、`scene_chrono_dial` **`40.6 FPS`**、`scene_media_console` **`30.7 FPS`**）。点击层级胶囊可切换配置并对照基线加速比，展开任意条目可查看真实帧缓冲截图、脏区叠加框、6 阶段耗时与对应源码：

<TuningBenchmark profile="esp32-s3" />

- **开发板条目**：具体商业开发板（如 Waveshare / M5Stack / 正点原子等）若存在专属 Octal PSRAM 时序、QSPI 引脚或屏驱刷新率差异，可在本节下方以 `### <开发板型号>` 追加记录。
