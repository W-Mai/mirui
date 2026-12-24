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

以下数据在 **ESP32-C3 rev v0.4**（160 MHz RV32IMC，4 MiB QIO 80 MHz Flash，片上 `128×128` `RGB565Swapped` 32 KiB 帧缓冲）上运行 `mirui-bench` 全部 21 项标准基准实测采集：标准画质下，启用 `rwtext_hook.x` 将热点光栅、字形解码与 Flexbox 函数放入片上 SRAM `.rwtext`（IRAM 从 `2.6 KiB` 增至 `65.4 KiB`，静态数据 `17.5 KiB`、运行期片上堆峰值 `138.9 KiB`）后，`mirui Score v1` 从 **C-355** 提升至 **C-451**（`+27.0%`，稳定性 `98/100`）；进一步启用[精锐实战档](../ui-and-rendering.md#embedded-crisp)（1:1 多字号 `A4` 点阵 + `SwQuality::CRISP` + 关闭 `quad-aa`）后跃升至 **C-588**（相对最优标准档 **`+30.4%`**，相对默认基线 **`+65.6%`**），三项综合应用全部跨过 30 FPS 流畅线（30 FPS 综合 CPU 占用约 `82%`，`scene_orbit_cockpit` **`38.2 FPS`**、`scene_chrono_dial` **`40.4 FPS`**、`scene_media_console` **`31.9 FPS`**），`cap_text_layout` 达 **`67.7 FPS`**、`cap_scroll_lazylist` 达 **`42.9 FPS`**，`vm_parity_orbit_cockpit` 达 **`34.3 FPS`**。ESP32-C3 无片外 PSRAM、片上总 SRAM 为 400 KiB（应用可用约 354 KiB），无法容纳 `Embedded (360×360)` 整帧缓冲（仅帧缓冲即占 259 KiB，叠加 ECS/文本/VM 堆与栈约 457 KiB），故本页仅记录 `Compact (128×128)` 档位（更大屏需走条带分块刷屏）。切换 **CPU / 内存** 视图或展开任意条目可查看目标帧率 CPU 占用、片上堆峰值、稳态分配次数、真实渲染截图与源码：

<TuningBenchmark profile="esp32-c3" />

- **[`esp32c3-animation`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-animation)**（ESP32-C3 Super Mini + ST7735S `128×128` 26 MHz SPI）：片上 32 KiB 帧缓冲配合局部脏区刷新可达 **160 FPS** 级响应。
- **[`esp32c3-chord-prompter`](https://github.com/W-Mai/mirui-examples/tree/main/examples/esp32c3-chord-prompter)**（同板并发 BLE GATT `esp-radio` + `trouble-host`）：BLE 射频会占用大量片上 SRAM，优先保证栈与堆余量，并将 `.rwtext` 严格控制在最小集合内。
