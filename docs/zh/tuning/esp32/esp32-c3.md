# ESP32-C3 调优指南 {#esp32-c3}

**硬件特征**：160 MHz 单核 RISC-V（RV32IMC，无 `A` 原子指令扩展）、400 KiB 片上 SRAM（无外置 PSRAM）、16 KiB I-Cache，常见搭配 `128×128`～`240×240` SPI TFT 屏。

ESP32-C3 的帧缓冲直接位于零等待片上 SRAM，不存在 PSRAM 总线墙，主要约束在于 **有限的片上 SRAM 总量**（尤其是并发开启 BLE / Wi-Fi 射频时）以及 **16 KiB I-Cache 的 XIP 取指抖动**。

---

## 关键固件配置 {#esp32-c3-recipe}

### 1. 严格控制堆、静态缓冲与镜像体积 {#esp32-c3-memory}

- 关闭非必需特性：`default-features = false` + `log-max-level-off` + `opt-level = "s"` + `AppConfig::mcu_standard()`（纯 `no_std` 默认即 2D 仿射，不引入 3D 透视表）；
- 帧缓冲直接放静态 `#[repr(C, align(32))]` BSS（例如 `128×128×2 = 32 KiB`），搭配 `ColorFormat::RGB565Swapped` 经 SPI DMA 零翻转直出。

### 2. 仅放 15–25 KiB 极热函数进 `.rwtext` {#esp32-c3-iram}

RISC-V 无需 `.literal.*`，按最热像素与布局函数收敛控制体积，为栈、堆与无线协议栈留足 SRAM：

```txt
/* rwtext_hook.x — ESP32-C3 紧凑版（约 15–25 KiB，为栈与 BLE 留足 SRAM） */
*(.text.*5mirui6render7texture6pixels*)
*(.text.*5mirui6render8backends2sw5label*draw_binary*)
*(.text.*5mirui6render8backends2sw9rect_fill*)
*(.text.*5mirui2ui6layout4flex*compute_node*)
```

### 3. 无原子指令扩展目标验证 {#esp32-c3-atomics}

`riscv32imc-unknown-none-elf` 不具备 `A` 原子扩展，升级依赖或改动底层并发代码后务必跑一次目标检查：

```bash
cargo build --lib --no-default-features --features quad-aa --target riscv32imc-unknown-none-elf
```

---

## 实机基准与参考工程 {#profile-esp32-c3}

以下数据在 **ESP32-C3 rev v0.4**（160 MHz RV32IMC，4 MiB QIO 80 MHz Flash，400 KiB 纯片上 SRAM、无外置 PSRAM）上运行 `mirui-bench` 全部 21 项标准基准实测采集：

- **`Compact (128×128)` 片上 32 KiB 整帧缓冲**：标准画质下，启用 `rwtext_hook.x` 将热点光栅、字形、`SnapshotTree` 布局与迭代绘制迁入片上 SRAM `.rwtext`（IRAM `2.6 KiB → 68.4 KiB`，静态数据 `20.5 KiB`，运行期片上堆峰值 `136.5 KiB`，栈余量 `32.0 KiB`）后，`mirui Score v1` 从 **C-388** 提升至 **C-467**（`+20.4%`，稳定性 `98/100`）；进一步启用[精锐实战档](../ui-and-rendering.md#embedded-crisp)（1:1 多字号 `A4` 点阵 + `SwQuality::CRISP` + `TextEngine::SIMPLE` + 关闭 `quad-aa`）后跃升至 **C-588**（堆峰值降至 `132.9 KiB`），三项综合应用全部跨过 30 FPS 流畅线（30 FPS 综合 CPU 占用约 `83%`，`scene_orbit_cockpit` **`35.6 FPS`**、`scene_chrono_dial` **`39.1 FPS`**、`scene_media_console` **`34.0 FPS`**），`cap_text_layout` 达 **`73.1 FPS`**、`cap_scroll_lazylist` 达 **`46.3 FPS`**，`vm_parity_orbit_cockpit` 达 **`36.1 FPS`**；
- **`Embedded (360×360)` 零 PSRAM `BandSurface` 16 行片上条带**：360×360 整帧缓冲（`253.1 KiB`）原本无法装入 ESP32-C3 400 KiB 片上 SRAM；改用 **`11.2 KiB`（16 行）`BandSurface` 条带渲染**并叠加路径/描边早期条带剔除后，纯片上 SRAM 即可零 PSRAM 完整跑通全部 21 项 360×360 基准并 100% 通过 0-LSB 黄金哈希校验——标准画质达 **E-118**（堆峰值 `165.2 KiB`、栈余量 `32.2 KiB`），精锐实战档（含 `TextEngine::SIMPLE`）达 **E-155**（`+31.4%`，堆峰值降至 `156.4 KiB`、栈余量 `32.3 KiB`，`cap_text_layout` **`13.8 FPS`**、`vm_parity_orbit_cockpit` **`33.7 FPS`**）。

切换上方档位、**CPU / 内存**视图或展开任意条目可查看目标帧率 CPU 占用、片上堆峰值、稳态分配次数、真实渲染截图与源码：

<TuningBenchmark profile="esp32-c3" />

- **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)**（ESP32-C3 Super Mini + ST7735S `128×128` 26 MHz SPI）：片上 32 KiB 帧缓冲配合局部脏区刷新可达 **160 FPS** 级响应。
- **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)**（同板并发 BLE GATT `esp-radio` + `trouble-host`）：BLE 射频会占用大量片上 SRAM，优先保证栈与堆余量，并将 `.rwtext` 严格控制在最小集合内。
